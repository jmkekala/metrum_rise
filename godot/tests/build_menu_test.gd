# SPDX-License-Identifier: GPL-3.0-or-later

## The bottom menu in the full scene: its categories and lists, the way from panel to strip and
## back, the keys, and that every pick sets the tool the tile stands for. Run in the isolated
## profile: `./run.sh --test` or tools/godot_isolated.py.
extends SceneTree

const TIMEOUT_MS := 60_000
# The orbit distance in the camera's view state.
const DISTANCE := 5

var _failed := 0
var _input: Node
var _menu: Control
var _main: Node

func _initialize() -> void:
	_run.call_deferred()

func _expect(ok: bool, what: String) -> void:
	if not ok:
		_failed += 1
		push_error("FAIL: " + what)

# The menu draws itself once, after everything a tool change does.
func _settle() -> void:
	await process_frame
	await process_frame

func _key(code: Key) -> void:
	var event := InputEventKey.new()
	event.keycode = code
	event.pressed = true
	_input._unhandled_input(event)
	await _settle()

func _press(id: String) -> void:
	_menu.bar.entry(id).pressed.emit()
	await _settle()

func _tile(key: String) -> void:
	var tile: Button = _menu.panel.tile(key)
	_expect(tile != null, "the open list has %s" % key)
	if tile != null:
		tile.pressed.emit()
	await _settle()

func _is_panel(category: String) -> bool:
	return _menu.open == category and _menu.panel.visible and not _menu.strip.visible

func _is_strip(category: String) -> bool:
	return _menu.open == category and _menu.strip.visible and not _menu.panel.visible

func _is_closed() -> bool:
	return _menu.open == "" and not _menu.panel.visible and not _menu.strip.visible

func _run() -> void:
	if not OS.get_user_data_dir().to_lower().contains("godot-tests"):
		push_error("build_menu_test must run in the isolated profile from ./run.sh --test")
		quit(1)
		return
	_main = load("res://scenes/Main.tscn").instantiate()
	# Own scene startup without the menu launch flow.
	_main.set_script(null)
	root.add_child(_main)
	current_scene = _main
	await _settle()
	_input = _main.get_node("InputManager")
	_menu = _main.get_node("MainUI").build_menu
	_expect(_main.get_node("SimulationNode").create_blank_world(512.0, 512.0, 8.0, 0.0), "the blank world must load")
	_input._refresh_after_world_load()
	_input.set_simulation_speed(0.0)
	var deadline := Time.get_ticks_msec() + TIMEOUT_MS
	while not _input._world_ready and Time.get_ticks_msec() < deadline:
		await process_frame
	_expect(_input._world_ready, "the world must become ready for input")
	# After the handover, which loads the profile's own packs.
	_expect(_main.get_node("SimulationNode").load_asset_packs(ProjectSettings.globalize_path("res://bootstrap/mods"), PackedStringArray(["parking", "healthcare", "leisure"])).is_empty(), "the bundled packs must load")
	await _settle()

	_expect(_menu.bar.titles() == ["Roads", "Zoning", "Buildings", "Terrain", "Bulldoze"], "the bar's entries")
	_expect(_is_closed(), "the menu starts closed")
	await _test_panel_and_strip()
	await _test_keys()
	await _test_roads()
	await _test_buildings()
	await _test_terrain()
	await _test_zoning()
	await _test_scrolling()
	_main.queue_free()
	await _settle()
	print("build_menu_test: ", "PASS" if _failed == 0 else "%d FAILED" % _failed)
	quit(0 if _failed == 0 else 1)

func _test_panel_and_strip() -> void:
	await _press("roads")
	_expect(_is_panel("roads") and _input.current_tool == _input.Tool.NONE, "a category opens with nothing picked")
	await _tile("type:builtin:road_4l")
	_expect(_is_strip("roads") and _input.current_tool == _input.Tool.ROAD, "a pick leaves the strip")
	_menu.strip.show_all.pressed.emit()
	await _settle()
	_expect(_is_panel("roads") and _input.current_tool == _input.Tool.ROAD, "Show all keeps the road in hand")
	_expect(_menu.panel.tile("type:builtin:road_4l").chosen, "and its tile marked")
	await _tile("type:builtin:road_4l")
	_expect(_is_strip("roads"), "picking it again goes back to the strip")
	await _press("roads")
	_expect(_is_panel("roads"), "the category again shows the panel")
	await _press("roads")
	_expect(_is_closed() and _input.current_tool == _input.Tool.NONE, "and once more closes it with its tool")
	await _press("roads")
	await _tile("type:builtin:road_2l")
	await _press("terrain")
	_expect(_is_panel("terrain") and _input.current_tool == _input.Tool.NONE, "another category puts the road away")
	await _press("bulldoze")
	_expect(_is_closed() and _input.current_tool == _input.Tool.BULLDOZE, "Bulldoze closes the panel")
	_expect(_menu.bar.entry("bulldoze").chosen, "and is marked")
	await _press("bulldoze")
	_expect(_input.current_tool == _input.Tool.NONE and not _menu.bar.entry("bulldoze").chosen, "Bulldoze again stops")

func _test_keys() -> void:
	await _key(KEY_R)
	_expect(_is_strip("roads") and _input.current_tool == _input.Tool.ROAD, "R draws at once")
	await _key(KEY_R)
	_expect(_is_closed(), "R again closes")
	await _key(KEY_R)
	await _key(KEY_ESCAPE)
	_expect(_is_panel("roads") and _input.current_tool == _input.Tool.NONE, "Esc puts the road down and shows the panel")
	await _key(KEY_2)
	_expect(_is_strip("roads") and _menu.roads.current() == "type:" + _road_ids()[1], "2 picks the second tile: %s" % _menu.roads.current())
	await _key(KEY_ESCAPE)
	await _key(KEY_ESCAPE)
	_expect(_is_closed(), "Esc twice closes")
	await _key(KEY_O)
	_expect(_is_strip("roads") and _menu.roads.diameter.visible, "O shows the diameter")
	await _key(KEY_V)
	_expect(_menu.roads.current() == "edit_road" and not _menu.roads.diameter.visible, "V edits roads")
	_menu.strip.closed.emit()
	await _settle()
	_expect(_is_closed() and _input.current_tool == _input.Tool.NONE, "the cross closes and puts the tool away")
	await _key(KEY_Z)
	_expect(_is_panel("zoning"), "Z opens Zoning")
	await _key(KEY_Z)
	_expect(_is_closed(), "Z again closes it")

func _road_ids() -> Array:
	var ids := []
	for type: Dictionary in _main.get_node("SimulationNode").get_road_types()["types"]:
		if type["usable"]:
			ids.append(type["id"])
	return ids

func _test_roads() -> void:
	await _press("roads")
	_menu.panel.row("All").pressed.emit()
	await _settle()
	_expect(_menu.panel.tiles.map(func(tile: Button) -> String: return tile.item["key"]) ==
		_road_ids().map(func(id: String) -> String: return "type:" + id), "All lists the usable types in Rust's order")
	_expect(_menu.panel.tiles[0].number == "1", "the first tile has key 1")
	_menu.panel.row("Junctions and edits").pressed.emit()
	await _settle()
	await _tile("zebra")
	_expect(_input.current_tool == _input.Tool.ZEBRA and _is_strip("roads"), "the zebra tile")
	await _press("roads")
	_menu.panel.row("Your road types").pressed.emit()
	await _settle()
	await _tile("new:path")
	var builder: Node = _main.get_node("MainUI").road_builder
	_expect(builder.is_open() and not _menu.panel.visible, "the road builder takes the panel's place")
	_expect(builder.parts.size() == 1 and builder.parts[0]["kind"] == "footpath" and builder.parts[0]["cycling"]
		and bool(builder.check.get("is_valid", false)), "it starts on a walking and cycling path that can be made: %s %s" % [builder.parts, builder.check])
	builder.close()
	await _settle()
	_expect(_menu.panel.visible, "the panel comes back")
	_menu.close()
	await _settle()

func _test_buildings() -> void:
	await _press("buildings")
	_expect(_is_panel("buildings"), "Buildings opens")
	var items: Array = _menu.buildings.items_of(_menu.buildings.lists()[0])
	_expect(not items.is_empty(), "the bundled packs have buildings")
	for item: Dictionary in items:
		_expect(item["cost"] > 0.0 and item["price"].begins_with("$"), "%s has a price" % item["name"])
	_expect(_menu.buildings.lists().slice(1).all(func(list: Dictionary) -> bool: return not list["groups"][0]["items"].is_empty()),
		"only classes with buildings are listed")
	_expect(_menu.buildings.class_icon("a_packs_own") == "other" and _menu.buildings.class_title("a_packs_own") == "A Packs Own",
		"a pack's own class has a name and an icon")
	await _tile(items[0]["key"])
	_expect(_is_strip("buildings") and _menu.buildings.current() == items[0]["key"], "a building is picked")
	_menu.close()
	await _settle()

func _test_terrain() -> void:
	await _press("terrain")
	await _tile("shape:2")
	_expect(_input.current_tool == _input.Tool.SCULPT and _input.terrain_brush.mode == 2 and _is_strip("terrain"), "Flatten")
	await _key(KEY_ESCAPE)
	_expect(_is_panel("terrain") and _input.terrain_brush.mode == 2, "Esc puts Flatten down as it is")
	await _tile("land:4")
	_expect(_input.current_tool == _input.Tool.BIOME and _input.biome_brush.option_index == 4, "a land type")
	_input.biome_brush.option_index = 5
	await _settle()
	_expect(_menu.terrain.current() == "land:5" and _is_strip("terrain"), "the wheel's step shows")
	_menu.show_all()
	await _settle()
	_menu.panel.row("Shrubs").pressed.emit()
	await _settle()
	var shrub: int = _menu.terrain.group_options("shrubs")[1]
	await _tile("plant:%d" % shrub)
	_expect(_input.current_tool == _input.Tool.VEGETATION and _input.vegetation_tool.option_index == shrub, "a shrub")
	await _key(KEY_E)
	_expect(_menu.terrain.current() == _menu.terrain.REMOVE and _is_strip("terrain"), "E removes")
	_menu.close()
	await _settle()
	_expect(_input.vegetation_tool.mode == 0, "the next visit plants")

func _test_zoning() -> void:
	await _press("zoning")
	_expect(_is_panel("zoning") and _input.parcel_outlines.shown and not _input.paint_tool.active, "the parcels show and nothing paints yet")
	await _tile("control:1")
	_expect(_is_panel("zoning") and _input.paint_tool.control == 1, "Block is chosen in the panel")
	_expect(_menu.panel.tile("control:1").chosen and not _menu.panel.tile("control:0").chosen, "and marked")
	await _tile("value:7")
	_expect(_is_strip("zoning") and _input.paint_tool.active and _input.paint_tool.value == 7, "Factories paints")
	await _key(KEY_ESCAPE)
	_expect(_is_panel("zoning") and _input.parcel_outlines.shown and not _input.paint_tool.active, "Esc keeps the parcels")
	_menu.close()
	await _settle()
	_expect(not _input.parcel_outlines.shown, "closing hides them")

# A scroll over the open panel moves its list and leaves the camera; over the city it zooms.
func _test_scrolling() -> void:
	# The pointer needs a window with room for the menu.
	root.size = Vector2i(1600, 1000)
	await _press("roads")
	var panel: Control = _menu.panel
	var spacer := Control.new()
	spacer.custom_minimum_size.y = 4000.0
	panel._lines.add_child(spacer)
	await _settle()
	_input._camera_window_focused = true
	var camera: Node = root.get_camera_3d()
	var zoom: float = camera.get_view_state()[DISTANCE]
	var over: Vector2 = panel.tiles[0].get_global_rect().get_center()
	await _scroll(over, false)
	_expect(panel._scroll.scroll_vertical > 0, "a two-finger scroll moves the list")
	panel._scroll.scroll_vertical = 0
	await _scroll(over, true)
	_expect(panel._scroll.scroll_vertical > 0, "the wheel moves the list")
	_expect(is_equal_approx(camera.get_view_state()[DISTANCE], zoom), "scrolling the list does not zoom")
	_menu.close()
	await _settle()
	_expect(is_equal_approx(camera.get_view_state()[DISTANCE], zoom), "closing the menu does not zoom")
	await _scroll(root.get_visible_rect().size * Vector2(0.5, 0.4), false)
	_expect(not is_equal_approx(camera.get_view_state()[DISTANCE], zoom), "a scroll over the city zooms")

func _scroll(at: Vector2, wheel: bool) -> void:
	var motion := InputEventMouseMotion.new()
	motion.position = at
	motion.global_position = at
	root.push_input(motion, true)
	await _settle()
	if wheel:
		for pressed in [true, false]:
			var notch := InputEventMouseButton.new()
			notch.button_index = MOUSE_BUTTON_WHEEL_DOWN
			notch.pressed = pressed
			notch.position = at
			notch.global_position = at
			root.push_input(notch, true)
	else:
		var pan := InputEventPanGesture.new()
		pan.position = at
		pan.delta = Vector2(0.0, 2.0)
		root.push_input(pan, true)
	for frame in 20:
		await process_frame
