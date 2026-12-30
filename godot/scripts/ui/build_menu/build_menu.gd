# SPDX-License-Identifier: GPL-3.0-or-later

## The bottom menu: a bar of categories, and above it either the open category's panel or, while
## something is picked, the strip that keeps the city in view. The tools own what is picked; the
## menu follows them, so a key, the wheel and a click all end in the same place.
##
## A category opens on its panel with nothing picked. Picking leaves the strip; "Show all" or the
## category again brings the panel back with the pick still in hand; the category once more, or the
## cross, closes the menu and puts the tool away. Esc and a right click put down the pick and bring
## the panel back; Esc again closes it. A tool switched off by its own key closes the menu.
## The menu steps aside while the road builder is open.
extends VBoxContainer

const Look = preload("res://scripts/ui/build_menu/build_look.gd")
const Bar = preload("res://scripts/ui/build_menu/build_bar.gd")
const Panel_ = preload("res://scripts/ui/build_menu/build_panel.gd")
const Strip = preload("res://scripts/ui/build_menu/build_strip.gd")
const Page = preload("res://scripts/ui/build_menu/build_page.gd")
const RoadsPage = preload("res://scripts/ui/build_menu/roads_page.gd")
const ZoningPage = preload("res://scripts/ui/build_menu/zoning_page.gd")
const BuildingsPage = preload("res://scripts/ui/build_menu/buildings_page.gd")
const TerrainPage = preload("res://scripts/ui/build_menu/terrain_page.gd")
const InputManager = preload("res://scripts/core/input_manager.gd")
const SceneLighting = preload("res://scripts/core/scene_lighting.gd")
const UIStyle = preload("res://scripts/ui/ui_style.gd")
## Reached by the UI scale setting to measure the menu again.
const GROUP := &"build_menu"
const NIGHT_SUN_DEG := 2.0

const CATEGORY_OF := {
	InputManager.Tool.ROAD: "roads", InputManager.Tool.WALKWAY: "roads", InputManager.Tool.ROUNDABOUT: "roads",
	InputManager.Tool.SELECT: "roads", InputManager.Tool.ZEBRA: "roads", InputManager.Tool.ZONING: "zoning",
	InputManager.Tool.SERVICES: "buildings", InputManager.Tool.INDUSTRY: "buildings",
	InputManager.Tool.SCULPT: "terrain", InputManager.Tool.VEGETATION: "terrain", InputManager.Tool.BIOME: "terrain",
}

var roads := RoadsPage.new()
var zoning := ZoningPage.new()
var buildings := BuildingsPage.new()
var terrain := TerrainPage.new()
var bar := Bar.new()
var panel := Panel_.new()
var strip := Strip.new()
## The open category, empty when the menu is closed.
var open := ""

var _pages := {"roads": roads, "zoning": zoning, "buildings": buildings, "terrain": terrain}
# The list each category shows.
var _list := {}
# The panel rather than the strip.
var _full := false
var _input_manager: Node
var _road_builder: Node
var _refresh_queued := false
var _relist := true

## Gives the pages their tools. Call before the menu enters the tree.
func setup(input_manager: Node, road_tool: Node3D) -> void:
	_input_manager = input_manager
	roads.road_tool = road_tool
	for page: Page in _pages.values():
		page.input_manager = input_manager

## The road builder is made after the menu.
func attach_road_builder(road_builder: Node) -> void:
	_road_builder = road_builder
	roads.road_builder = road_builder
	road_builder.window.visibility_changed.connect(_queue_refresh)

func _ready() -> void:
	add_to_group(GROUP)
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	_apply_look()
	for sheet: Control in [panel, strip, bar]:
		sheet.size_flags_horizontal = Control.SIZE_SHRINK_CENTER
		# Each sheet, never this box: it fills the window whatever it shows (`UI-27`).
		sheet.add_to_group("debug_console_keep_clear")
		add_child(sheet)
	panel.hide()
	strip.hide()
	for id: String in _pages:
		var page: Page = _pages[id]
		add_child(page)
		page.picked_changed.connect(_queue_refresh)
		page.relisted.connect(func() -> void:
			_relist = true
			_queue_refresh())
		for control in page.option_controls():
			strip.hold(control)
	buildings.picture_ready.connect(func() -> void:
		panel.redraw_tiles()
		strip.redraw_picture())
	bar.entry_pressed.connect(press)
	panel.item_pressed.connect(pick)
	panel.list_pressed.connect(show_list)
	panel.closed.connect(close)
	strip.show_all_pressed.connect(show_all)
	strip.closed.connect(close)
	_input_manager.tool_changed.connect(_on_tool_changed)

func _process(_delta: float) -> void:
	if (SceneLighting.current_sun_elevation_deg < NIGHT_SUN_DEG) != Look.night:
		refresh_look()

## Measures and colours everything again: the UI scale or the time of day changed.
func refresh_look() -> void:
	_apply_look()
	_relist = true
	_queue_refresh()

func _apply_look() -> void:
	Look.scale = UIStyle.ui_scale()
	Look.night = SceneLighting.current_sun_elevation_deg < NIGHT_SUN_DEG
	add_theme_constant_override("separation", int(Look.px(8)))
	theme = Look.theme()

## The city's money: what it cannot pay for is priced in red.
func set_money(amount: float) -> void:
	Look.money = amount
	if panel.visible:
		panel.redraw_tiles()
	strip.refresh_price()

## A bar entry's click, or its key.
func press(id: String) -> void:
	if id == "bulldoze":
		_input_manager._toggle_tool(InputManager.Tool.BULLDOZE)
	elif open != id:
		_input_manager._cancel_active_tool()
		_open(id, true)
	elif _full:
		close()
	else:
		show_all()

## Closes the menu and puts its tool away.
func close() -> void:
	_open("", false)
	_input_manager._cancel_active_tool()

## Shows the open category's panel, on a list that has the picked item.
func show_all() -> void:
	_open(open, true)

## Puts the picked item down and brings its panel back.
func put_down() -> void:
	_input_manager._cancel_active_tool()
	if open != "":
		_open(open, true)

## Closes the panel; false when it was not open.
func close_panel() -> bool:
	if open == "":
		return false
	close()
	return true

## Shows list `id` of the open category.
func show_list(id: String) -> void:
	_list[open] = id
	_relist = true
	_queue_refresh()

## Picks `key` of the open category, as its tile does.
func pick(key: String) -> void:
	var page: Page = _pages[open]
	page.pick(key)
	if page.current() == key:
		_full = false
	_queue_refresh()

## Picks `key` of category `id`, opening it.
func pick_in(id: String, key: String) -> void:
	_open(id, _full)
	pick(key)

## Runs number key `digit` on the open list's tiles; false when the menu is closed, so the digit
## keeps its other meaning.
func number_key(digit: int) -> bool:
	if open == "":
		return false
	if _builder_open():
		return true
	_refresh()
	var numbered: Array = panel.tiles.filter(func(tile: Button) -> bool: return not tile.number.is_empty())
	if digit >= 1 and digit <= numbered.size():
		numbered[digit - 1].pressed.emit()
	return true

## Lists the road types again after a library edit.
func refresh_road_types() -> void:
	roads.forget()
	_relist = true
	_queue_refresh()

func _open(id: String, full: bool) -> void:
	if open != id:
		if open != "":
			_pages[open].set_open(false)
		open = id
		if id != "":
			_pages[id].set_open(true)
		_relist = true
	_full = full
	_queue_refresh()

func _on_tool_changed(tool: int) -> void:
	if tool == InputManager.Tool.NONE:
		# Switching tools passes through none; only a tool that stays off closes its strip.
		_close_idle_strip.call_deferred()
	else:
		_open(CATEGORY_OF.get(tool, ""), false)
	_queue_refresh()

func _close_idle_strip() -> void:
	if _input_manager.current_tool == InputManager.Tool.NONE and not _full and open != "":
		_open("", false)

func _builder_open() -> bool:
	return _road_builder != null and _road_builder.is_open()

# Many things change at once when a tool does; the menu is drawn once, after them.
func _queue_refresh() -> void:
	if not _refresh_queued:
		_refresh_queued = true
		_refresh.call_deferred()

func _refresh() -> void:
	_refresh_queued = false
	bar.mark("bulldoze" if _input_manager.current_tool == InputManager.Tool.BULLDOZE else open)
	if open == "":
		panel.hide()
		strip.hide()
		return
	var page: Page = _pages[open]
	var picked := page.current()
	var item := page.item(picked)
	var full := _full or item.is_empty()
	_follow_pick(page, picked)
	if _relist:
		_relist = false
		panel.show_lists(page.lists(), _list[open], page.panel_height())
	panel.visible = full and not _builder_open()
	strip.visible = not full and not _builder_open()
	if strip.visible:
		strip.show_item(item, page.options(picked))
	panel.mark(picked, page.marked_beside())

# Keeps the open list one that has the picked item.
func _follow_pick(page: Page, picked: String) -> void:
	var lists := page.lists()
	var shown := lists.filter(func(list: Dictionary) -> bool: return list["id"] == _list.get(open, ""))
	var has_pick := func(list: Dictionary) -> bool:
		return Page.items_of(list).any(func(item: Dictionary) -> bool: return item["key"] == picked)
	if shown.is_empty():
		_set_list(lists[0]["id"])
	# A pick from the contents itself, or no pick, leaves the list as the player left it.
	if picked == "" or _full or (not shown.is_empty() and has_pick.call(shown[0])):
		return
	for list: Dictionary in lists:
		if list.has("groups") and has_pick.call(list):
			_set_list(list["id"])
			return

func _set_list(id: String) -> void:
	if _list.get(open, "") != id:
		_list[open] = id
		_relist = true
