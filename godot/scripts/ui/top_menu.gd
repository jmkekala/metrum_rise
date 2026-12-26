# SPDX-License-Identifier: GPL-3.0-or-later

## Shared top menu bar for gameplay and editor scenes.
##
## The menu is attached by each scene root and dispatches to that root's
## menu_* helpers so gameplay and editor flows can stay scene-specific.
extends CanvasLayer

const UIStyle = preload("res://scripts/ui/ui_style.gd")
const EditorTheme = preload("res://scripts/ui/editor_theme.gd")
const EconomyOverviewWindow = preload("res://scripts/ui/economy_overview.gd")
const OptionsMenu = preload("res://scripts/ui/options_menu.gd")
const DayCycleConfig = preload("res://scripts/core/day_cycle.gd")
const WindowResizeHandles = preload("res://scripts/ui/window_resize_handles.gd")
const PauseMenu = preload("res://scripts/ui/pause_menu.gd")
const SaveBrowser = preload("res://scripts/ui/save_browser.gd")

const BAR_HEIGHT := 28

const SCENE_GAMEPLAY := "gameplay"
const SCENE_ASSET_EDITOR := "asset_editor"
const SCENE_WORLD_EDITOR := "world_editor"

enum ActionId {
	FILE_NEW_GAME = 1,
	FILE_SAVE = 2,
	FILE_LOAD = 3,
	FILE_RETURN_TO_GAME = 4,
	FILE_QUIT = 5,
	FILE_NEW_WORLD = 6,
	FILE_OPEN_WORLD = 7,
	FILE_SAVE_AS = 8,
	FILE_NEW_ASSET = 9,
	FILE_OPTIONS = 70,
	FILE_EXPORT_ASSET = 71,
	FILE_MAIN_MENU = 72,
	VIEW_TOGGLE_ZONING = 10,
	VIEW_OVERLAY_NONE = 11,
	VIEW_OVERLAY_POLLUTION = 12,
	VIEW_OVERLAY_NOISE = 13,
	VIEW_OVERLAY_DESIRABILITY = 14,
	VIEW_OVERLAY_DEPOSITS = 15,
	CITY_STATS = 20,
	CITY_ECONOMY = 21,
	CITY_DEMAND = 22,
	TOOLS_OPEN_ASSET_EDITOR = 30,
	HELP_SHORTCUTS = 40,
	HELP_ABOUT = 41,
	ASSET_RELOAD_PACKS = 50,
	ASSET_IMPORT_MESH = 51,
	ASSET_RESET_LAYOUT = 52,
	TOOLS_TIME_OF_DAY_CYCLE = 80,
	# One id per DayCycleConfig.PRESET_HOURS entry, in table order, so the menu never has to
	# keep a hand-written enum in step with the hours themselves.
	TOOLS_TIME_OF_DAY_FIRST = 81,
	# One id per WEATHER_SCENARIOS entry, then one per LOOK_PRESETS entry, in table order.
	TOOLS_WEATHER_AUTOMATIC = 89,
	TOOLS_WEATHER_FIRST = 90,
	TOOLS_LOOK_FIRST = 100,
}

# Labels in the order of the Rust WeatherScenario indices that set_weather_scenario takes.
const WEATHER_SCENARIOS := ["Clear", "Fair Cumulus", "Overcast", "Storm", "Rain"]
# Rain has no rendering in the game yet, so the menus hide it; its index and action IDs stay.
const HIDDEN_RAIN_SCENARIO := 4
# One-click looks: an hour from DayCycleConfig.PRESET_HOURS and a weather scenario index.
const LOOK_PRESETS := [
	["Misty Lake Morning", "Morning", 0],
	["Fair Summer Midday", "Midday", 1],
	["Golden Afternoon", "Afternoon", 0],
	["Overcast Morning", "Morning", 2],
	["Storm at Dusk", "Evening", 3],
	["Rainy Afternoon", "Afternoon", 4],
	["Clear Night", "Midnight", 0],
]

var scene_kind: String = SCENE_GAMEPLAY

var _scene_root: Node
var _windows: Dictionary = {}
var _options_menu = null
var _shell: PanelContainer
var _bar_margin: MarginContainer
var _bar_row: HBoxContainer
var _menu_bar: MenuBar
var _time_of_day_popup: PopupMenu
var _weather_popup: PopupMenu
var _theme_switch: CheckButton
var _theme_mode: String = EditorTheme.MODE_DARK
var _syncing_theme_switch: bool = false
var _pause_menu: PauseMenu
# The simulation speed the pause menu stopped, restored when it closes.
var _resume_speed := 0.0

func _ready() -> void:
	layer = 100
	_scene_root = get_parent()
	if scene_kind.is_empty():
		scene_kind = _detect_scene_kind()
	_build_menu_bar()
	if scene_kind == SCENE_GAMEPLAY:
		_build_pause_menu()

func _build_menu_bar() -> void:
	var root := Control.new()
	add_child(root)
	root.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	root.mouse_filter = Control.MOUSE_FILTER_IGNORE

	_shell = PanelContainer.new()
	root.add_child(_shell)
	_shell.set_anchors_and_offsets_preset(Control.PRESET_TOP_WIDE)
	_shell.offset_bottom = BAR_HEIGHT
	_shell.mouse_filter = Control.MOUSE_FILTER_STOP
	# The debug console opens below the bar.
	_shell.add_to_group("debug_console_keep_clear")

	_bar_margin = MarginContainer.new()
	_bar_margin.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_bar_margin.add_theme_constant_override("margin_left", 6)
	_bar_margin.add_theme_constant_override("margin_right", 8)
	_bar_margin.add_theme_constant_override("margin_top", 2)
	_bar_margin.add_theme_constant_override("margin_bottom", 2)
	_shell.add_child(_bar_margin)

	_bar_row = HBoxContainer.new()
	_bar_row.add_theme_constant_override("separation", 6)
	_bar_margin.add_child(_bar_row)

	_menu_bar = MenuBar.new()
	_bar_row.add_child(_menu_bar)
	_menu_bar.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_menu_bar.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_menu_bar.prefer_global_menu = false
	_menu_bar.flat = true

	match scene_kind:
		SCENE_GAMEPLAY:
			_build_gameplay_menus(_menu_bar)
		SCENE_ASSET_EDITOR:
			_build_asset_editor_menus(_menu_bar)
		SCENE_WORLD_EDITOR:
			_build_world_editor_menus(_menu_bar)

	if _scene_root and _scene_root.has_method("get_ui_theme_mode"):
		_theme_mode = EditorTheme.normalize_mode(str(_scene_root.get_ui_theme_mode()))
		_build_theme_switch()
	_apply_theme()

func set_editor_theme_mode(mode: String) -> void:
	_theme_mode = EditorTheme.normalize_mode(mode)
	_apply_theme()

func _build_theme_switch() -> void:
	_theme_switch = CheckButton.new()
	_theme_switch.tooltip_text = "Toggle editor theme"
	_theme_switch.focus_mode = Control.FOCUS_NONE
	_theme_switch.custom_minimum_size.x = 96.0
	_theme_switch.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	_theme_switch.toggled.connect(_on_theme_switch_toggled)
	_bar_row.add_child(_theme_switch)

func _apply_theme() -> void:
	if _scene_root and _scene_root.has_method("get_ui_theme_mode"):
		_theme_mode = EditorTheme.normalize_mode(str(_scene_root.get_ui_theme_mode()))
	if _shell:
		_shell.add_theme_stylebox_override("panel", EditorTheme.style_box(_theme_mode, "bg", 0, 0))
	if _menu_bar:
		EditorTheme.style_menu_bar(_menu_bar, _theme_mode)
	for popup in find_children("*", "PopupMenu", true, false):
		EditorTheme.style_popup_menu(popup as PopupMenu, _theme_mode)
	if _theme_switch:
		_syncing_theme_switch = true
		_theme_switch.button_pressed = _theme_mode == EditorTheme.MODE_DARK
		_theme_switch.text = "Light" if _theme_mode == EditorTheme.MODE_LIGHT else "Dark"
		EditorTheme.style_control(_theme_switch, _theme_mode)
		_syncing_theme_switch = false

func _on_theme_switch_toggled(_enabled: bool) -> void:
	if _syncing_theme_switch:
		return
	if not _scene_root or not _scene_root.has_method("menu_toggle_ui_theme"):
		return
	var next_mode = _scene_root.menu_toggle_ui_theme()
	if next_mode is String:
		set_editor_theme_mode(next_mode)

func _build_gameplay_menus(menu_bar: MenuBar) -> void:
	var file_popup := _add_menu_popup(menu_bar, "File")
	file_popup.add_item("New Game", ActionId.FILE_NEW_GAME)
	file_popup.add_item("Load [Ctrl+L]", ActionId.FILE_LOAD)
	file_popup.add_item("Save [Ctrl+S]", ActionId.FILE_SAVE)
	file_popup.add_separator()
	file_popup.add_item("Options...", ActionId.FILE_OPTIONS)
	file_popup.add_separator()
	file_popup.add_item("Main Menu", ActionId.FILE_MAIN_MENU)
	file_popup.add_item("Quit", ActionId.FILE_QUIT)
	file_popup.id_pressed.connect(_on_file_menu_pressed)

	var view_popup := _add_menu_popup(menu_bar, "View")
	var overlays_popup := _create_popup_menu("Overlays")
	view_popup.add_submenu_node_item("Overlays", overlays_popup)
	view_popup.add_separator()
	view_popup.add_item("Toggle Zoning Overlay", ActionId.VIEW_TOGGLE_ZONING)
	view_popup.id_pressed.connect(_on_view_menu_pressed)
	overlays_popup.add_item("None [7]", ActionId.VIEW_OVERLAY_NONE)
	overlays_popup.add_item("Pollution [8]", ActionId.VIEW_OVERLAY_POLLUTION)
	overlays_popup.add_item("Noise [9]", ActionId.VIEW_OVERLAY_NOISE)
	overlays_popup.add_item("Desirability [0]", ActionId.VIEW_OVERLAY_DESIRABILITY)
	overlays_popup.add_item("Deposits [-]", ActionId.VIEW_OVERLAY_DEPOSITS)
	overlays_popup.id_pressed.connect(_on_view_menu_pressed)

	var city_popup := _add_menu_popup(menu_bar, "City")
	city_popup.add_item("City Statistics", ActionId.CITY_STATS)
	city_popup.add_item("Economy Overview", ActionId.CITY_ECONOMY)
	city_popup.add_item("Demand Overview", ActionId.CITY_DEMAND)
	city_popup.id_pressed.connect(_on_city_menu_pressed)

	var tools_popup := _add_menu_popup(menu_bar, "Tools")
	_time_of_day_popup = _create_popup_menu("Time of Day")
	tools_popup.add_submenu_node_item("Time of Day", _time_of_day_popup)
	_weather_popup = _create_popup_menu("Weather")
	tools_popup.add_submenu_node_item("Weather", _weather_popup)
	var looks_popup := _create_popup_menu("Looks")
	tools_popup.add_submenu_node_item("Looks", looks_popup)
	tools_popup.add_separator()
	tools_popup.add_item("Open Asset Editor", ActionId.TOOLS_OPEN_ASSET_EDITOR)
	tools_popup.id_pressed.connect(_on_tools_menu_pressed)
	_build_time_of_day_menu(_time_of_day_popup)
	# Automatic hands the weather to the seeded schedule; choosing a scenario holds that one.
	_weather_popup.add_check_item("Automatic", ActionId.TOOLS_WEATHER_AUTOMATIC)
	_weather_popup.add_separator()
	for index in range(WEATHER_SCENARIOS.size()):
		if index == HIDDEN_RAIN_SCENARIO:
			continue
		_weather_popup.add_item(WEATHER_SCENARIOS[index], ActionId.TOOLS_WEATHER_FIRST + index)
	_weather_popup.id_pressed.connect(_on_tools_menu_pressed)
	_weather_popup.about_to_popup.connect(_sync_weather_automatic)
	for index in range(LOOK_PRESETS.size()):
		if LOOK_PRESETS[index][2] == HIDDEN_RAIN_SCENARIO:
			continue
		looks_popup.add_item(LOOK_PRESETS[index][0], ActionId.TOOLS_LOOK_FIRST + index)
	looks_popup.id_pressed.connect(_on_tools_menu_pressed)

	var help_popup := _add_menu_popup(menu_bar, "Help")
	help_popup.add_item("Keyboard Shortcuts", ActionId.HELP_SHORTCUTS)
	help_popup.add_item("About", ActionId.HELP_ABOUT)
	help_popup.id_pressed.connect(_on_help_menu_pressed)

func _build_asset_editor_menus(menu_bar: MenuBar) -> void:
	var file_popup := _add_menu_popup(menu_bar, "File")
	file_popup.add_item("New Asset", ActionId.FILE_NEW_ASSET)
	file_popup.add_item("Export Asset…", ActionId.FILE_EXPORT_ASSET)
	file_popup.add_separator()
	file_popup.add_item("Open Draft [Ctrl+L]", ActionId.FILE_LOAD)
	file_popup.add_item("Save Draft [Ctrl+S]", ActionId.FILE_SAVE)
	file_popup.add_separator()
	file_popup.add_item("Quit", ActionId.FILE_QUIT)
	file_popup.id_pressed.connect(_on_file_menu_pressed)

	var asset_popup := _add_menu_popup(menu_bar, "Asset")
	asset_popup.add_item("Reload Packs", ActionId.ASSET_RELOAD_PACKS)
	asset_popup.add_item("Import Mesh...", ActionId.ASSET_IMPORT_MESH)
	asset_popup.id_pressed.connect(_on_asset_menu_pressed)
	var view_popup := _add_menu_popup(menu_bar, "View")
	view_popup.add_item("Reset layout", ActionId.ASSET_RESET_LAYOUT)
	view_popup.id_pressed.connect(func(id):
		if id == ActionId.ASSET_RESET_LAYOUT:
			_scene_root.menu_reset_layout()
	)

func set_asset_document_open(active: bool) -> void:
	if scene_kind != SCENE_ASSET_EDITOR:
		return
	for popup in _menu_bar.get_children():
		if popup is PopupMenu:
			for id in [ActionId.FILE_SAVE, ActionId.FILE_EXPORT_ASSET, ActionId.ASSET_IMPORT_MESH]:
				var index: int = popup.get_item_index(id)
				if index >= 0:
					popup.set_item_disabled(index, not active)

func _build_world_editor_menus(menu_bar: MenuBar) -> void:
	var file_popup := _add_menu_popup(menu_bar, "File")
	file_popup.add_item("New World [Ctrl+N]", ActionId.FILE_NEW_WORLD)
	file_popup.add_item("Open World [Ctrl+O]", ActionId.FILE_OPEN_WORLD)
	file_popup.add_item("Save [Ctrl+S]", ActionId.FILE_SAVE)
	file_popup.add_item("Save As...", ActionId.FILE_SAVE_AS)
	file_popup.add_separator()
	file_popup.add_item("Quit", ActionId.FILE_QUIT)
	file_popup.id_pressed.connect(_on_file_menu_pressed)

	var help_popup := _add_menu_popup(menu_bar, "Help")
	help_popup.add_item("Keyboard Shortcuts", ActionId.HELP_SHORTCUTS)
	help_popup.add_item("About", ActionId.HELP_ABOUT)
	help_popup.id_pressed.connect(_on_help_menu_pressed)

func _add_menu_popup(menu_bar: MenuBar, label: String) -> PopupMenu:
	var popup := _create_popup_menu(label)
	menu_bar.add_child(popup)
	return popup

func _create_popup_menu(label: String) -> PopupMenu:
	var popup := PopupMenu.new()
	popup.title = label
	popup.name = label.replace(" ", "")
	popup.prefer_native_menu = false
	popup.add_theme_color_override("font_color", UIStyle.TEXT_PRIMARY)
	popup.add_theme_color_override("font_hover_color", UIStyle.TEXT_PRIMARY)
	popup.add_theme_color_override("font_disabled_color", UIStyle.TEXT_DIM)
	return popup

func _on_file_menu_pressed(id: int) -> void:
	match id:
		ActionId.FILE_NEW_GAME:
			if _scene_root and _scene_root.has_method("menu_new_game"):
				_scene_root.menu_new_game()
		ActionId.FILE_NEW_WORLD:
			if _scene_root and _scene_root.has_method("menu_new_world"):
				_scene_root.menu_new_world()
		ActionId.FILE_OPEN_WORLD:
			if _scene_root and _scene_root.has_method("menu_open_world"):
				_scene_root.menu_open_world()
		ActionId.FILE_NEW_ASSET:
			if _scene_root and _scene_root.has_method("menu_new_asset"):
				_scene_root.menu_new_asset()
		ActionId.FILE_EXPORT_ASSET:
			if _scene_root and _scene_root.has_method("menu_export_asset"):
				_scene_root.menu_export_asset()
		ActionId.FILE_SAVE:
			if _scene_root and _scene_root.has_method("menu_save"):
				_scene_root.menu_save()
		ActionId.FILE_SAVE_AS:
			if _scene_root and _scene_root.has_method("menu_save_as"):
				_scene_root.menu_save_as()
		ActionId.FILE_LOAD:
			if _scene_root and _scene_root.has_method("menu_load"):
				_scene_root.menu_load()
		ActionId.FILE_RETURN_TO_GAME:
			if _scene_root and _scene_root.has_method("menu_return_to_game"):
				_scene_root.menu_return_to_game()
		ActionId.FILE_OPTIONS:
			_open_options_menu()
		ActionId.FILE_MAIN_MENU:
			if _scene_root and _scene_root.has_method("menu_main_menu"):
				_scene_root.menu_main_menu()
		ActionId.FILE_QUIT:
			if _scene_root and _scene_root.has_method("menu_quit"):
				_scene_root.menu_quit()
			else:
				get_tree().quit()

func _on_view_menu_pressed(id: int) -> void:
	match id:
		ActionId.VIEW_TOGGLE_ZONING:
			if _scene_root and _scene_root.has_method("menu_toggle_zoning_overlay"):
				_scene_root.menu_toggle_zoning_overlay()
		ActionId.VIEW_OVERLAY_NONE:
			_set_overlay_mode(0)
		ActionId.VIEW_OVERLAY_POLLUTION:
			_set_overlay_mode(1)
		ActionId.VIEW_OVERLAY_NOISE:
			_set_overlay_mode(2)
		ActionId.VIEW_OVERLAY_DESIRABILITY:
			_set_overlay_mode(3)
		ActionId.VIEW_OVERLAY_DEPOSITS:
			_set_overlay_mode(4)

func _on_city_menu_pressed(id: int) -> void:
	match id:
		ActionId.CITY_STATS:
			_open_window(_ensure_text_window(
				"city_stats",
				"City Statistics",
				[
					"Placeholder window",
					"",
					"Live population, housing, budget, and utility status",
					"will be wired to SimulationNode in a follow-up pass."
				],
				Vector2i(420, 220)
			))
		ActionId.CITY_ECONOMY:
			_open_window(_ensure_economy_overview_window())
		ActionId.CITY_DEMAND:
			_open_window(_ensure_text_window(
				"demand_overview",
				"Demand Overview",
				[
					"Placeholder window",
					"",
					"Residential, commercial, and industrial demand",
					"signals will be surfaced here in a later pass."
				],
				Vector2i(440, 220)
			))

# The clock and the daylight are separate: pinning an hour holds the sky and the sun while the
# simulation keeps running, so a player who dislikes night can keep the city moving through it.
func _build_time_of_day_menu(popup: PopupMenu) -> void:
	popup.add_radio_check_item("Follow Clock", ActionId.TOOLS_TIME_OF_DAY_CYCLE)
	# The separator carries the distinction the labels no longer spell out: above it the light
	# tracks the clock, below it the light is pinned to one hour.
	popup.add_separator()
	var labels: Array = DayCycleConfig.PRESET_HOURS.keys()
	for index in range(labels.size()):
		popup.add_radio_check_item(labels[index], ActionId.TOOLS_TIME_OF_DAY_FIRST + index)
	# Checked directly rather than through _select_time_of_day: dispatching here would release
	# a METRUM_TIME_OF_DAY pin the scene was deliberately started with.
	popup.set_item_checked(0, true)
	popup.id_pressed.connect(_on_tools_menu_pressed)

func _select_time_of_day(id: int) -> void:
	for index in range(_time_of_day_popup.item_count):
		_time_of_day_popup.set_item_checked(index, _time_of_day_popup.get_item_id(index) == id)
	if not _scene_root or not _scene_root.has_method("menu_set_time_of_day"):
		return
	if id == ActionId.TOOLS_TIME_OF_DAY_CYCLE:
		_scene_root.menu_set_time_of_day(-1.0)
		return
	var hours: Array = DayCycleConfig.PRESET_HOURS.values()
	_scene_root.menu_set_time_of_day(float(hours[id - ActionId.TOOLS_TIME_OF_DAY_FIRST]))

# The weather switches at once: a blend advances on simulation time, so a paused city would
# show nothing until it was resumed.
func _set_weather(index: int) -> void:
	if _scene_root and _scene_root.has_method("menu_set_weather"):
		_scene_root.menu_set_weather(index)
	_weather_popup.set_item_checked(_weather_popup.get_item_index(ActionId.TOOLS_WEATHER_AUTOMATIC), false)

# Read when the menu opens: the schedule's state lives in Rust and loads with a save.
func _sync_weather_automatic() -> void:
	var automatic: bool = (_scene_root.menu_weather_automatic()
		if _scene_root and _scene_root.has_method("menu_weather_automatic") else false)
	_weather_popup.set_item_checked(_weather_popup.get_item_index(ActionId.TOOLS_WEATHER_AUTOMATIC), automatic)

func _on_tools_menu_pressed(id: int) -> void:
	var presets: int = DayCycleConfig.PRESET_HOURS.size()
	if id >= ActionId.TOOLS_TIME_OF_DAY_CYCLE and id < ActionId.TOOLS_TIME_OF_DAY_FIRST + presets:
		_select_time_of_day(id)
		return
	if id == ActionId.TOOLS_WEATHER_AUTOMATIC:
		var index := _weather_popup.get_item_index(id)
		var automatic := not _weather_popup.is_item_checked(index)
		_weather_popup.set_item_checked(index, automatic)
		if _scene_root and _scene_root.has_method("menu_set_weather_automatic"):
			_scene_root.menu_set_weather_automatic(automatic)
		return
	if id >= ActionId.TOOLS_WEATHER_FIRST and id < ActionId.TOOLS_WEATHER_FIRST + WEATHER_SCENARIOS.size():
		_set_weather(id - ActionId.TOOLS_WEATHER_FIRST)
		return
	if id >= ActionId.TOOLS_LOOK_FIRST and id < ActionId.TOOLS_LOOK_FIRST + LOOK_PRESETS.size():
		var look: Array = LOOK_PRESETS[id - ActionId.TOOLS_LOOK_FIRST]
		var hour_index: int = DayCycleConfig.PRESET_HOURS.keys().find(look[1])
		_select_time_of_day(ActionId.TOOLS_TIME_OF_DAY_FIRST + hour_index)
		_set_weather(look[2])
		return
	match id:
		ActionId.TOOLS_OPEN_ASSET_EDITOR:
			if _scene_root and _scene_root.has_method("menu_open_asset_editor"):
				_scene_root.menu_open_asset_editor()

func _on_help_menu_pressed(id: int) -> void:
	match id:
		ActionId.HELP_SHORTCUTS:
			if scene_kind == SCENE_WORLD_EDITOR:
				_open_window(_ensure_text_window(
					"keyboard_shortcuts",
					"Keyboard Shortcuts",
					[
						"1  Raise terrain tool",
						"2  Lower terrain tool",
						"3  Level terrain tool",
						"4  Smooth terrain tool",
						"5  Slope terrain tool",
						"6  Lake fill tool",
						"7  Open water tool",
						"8  Coal deposit brush",
						"9  Deposit erase (coal and peat)",
						"0  Peat deposit brush",
						"Left Mouse  Sculpt terrain / capture level height / capture slope anchors",
						"Raise / Lower / Level / Smooth / Slope  Open brush submenu with Diameter m and Strength",
						"Coal / Peat  Open resource submenu with Diameter m and Richness %",
						"Slope: click first point, click second point, then brush",
						"Lake / Open Water: click once to preview, press OK to confirm",
						"Shift+Left Mouse  Remove nearest authored water feature / erase the active brush's coal or peat",
						"Escape  Cancel surface-fill preview / clear active tool",
						"Middle Mouse  Orbit camera",
						"Right Mouse  Pan camera",
						"W / A / S / D  Pan camera",
						"Mouse Wheel  Zoom camera",
						"Ctrl+N  New world",
						"Ctrl+O  Open world",
						"Ctrl+S  Save world"
					],
					Vector2i(440, 360)
				))
				return
			_open_window(_ensure_text_window(
				"keyboard_shortcuts",
				"Keyboard Shortcuts",
				[
					"R  Road tool",
					"X  Walkway tool",
					"O  Roundabout tool ([ and ] size); at the end of a road it makes a turning circle",
					"Z  Zoning tool",
					"V  Select tool",
					"Y  Terrain shaping",
					"Shift + wheel  Cycle terrain modes",
					"Ctrl + wheel  Resize terrain brush",
					"G  Cycle terrain brush strength",
					"Right Mouse  Invert Raise / Lower",
					"Ramp  Set A and B, then drag",
					"Space  Pause / unpause",
					"Escape  Cancel active tool",
					"Ctrl+S  Save",
					"Ctrl+L  Load",
					"Ctrl+Z  Undo",
					"Ctrl+Shift+Z  Redo terrain stroke",
					"F12  +1000000 money and enable private growth cheat",
					"7 / 8 / 9 / 0 / -  Overlay modes"
				],
				Vector2i(440, 500)
			))
		ActionId.HELP_ABOUT:
			_open_window(_ensure_text_window(
				"about",
				"About Metrum Rise",
				_about_lines(),
				Vector2i(420, 220)
			))

func _on_asset_menu_pressed(id: int) -> void:
	match id:
		ActionId.ASSET_RELOAD_PACKS:
			if _scene_root and _scene_root.has_method("menu_reload_packs"):
				_scene_root.menu_reload_packs()
		ActionId.ASSET_IMPORT_MESH:
			if _scene_root and _scene_root.has_method("menu_import_mesh"):
				_scene_root.menu_import_mesh()

func _set_overlay_mode(mode: int) -> void:
	if _scene_root and _scene_root.has_method("menu_set_overlay_mode"):
		_scene_root.menu_set_overlay_mode(mode)

func _ensure_text_window(key: String, title: String, lines: Array[String], size: Vector2i) -> Window:
	if _windows.has(key):
		return _windows[key]

	var window := Window.new()
	window.title = title
	window.unresizable = false
	window.exclusive = false
	window.close_requested.connect(window.hide)
	UIStyle.set_persistent_window_layout(
		window,
		"top_menu_%s" % key,
		size,
		Vector2i(220, 160),
		get_viewport()
	)

	var body := PanelContainer.new()
	body.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	body.add_theme_stylebox_override("panel", UIStyle.window_body_style())
	window.add_child(body)

	var margin := MarginContainer.new()
	margin.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	margin.add_theme_constant_override("margin_left", UIStyle.PAD_WINDOW)
	margin.add_theme_constant_override("margin_right", UIStyle.PAD_WINDOW)
	margin.add_theme_constant_override("margin_top", UIStyle.PAD_WINDOW)
	margin.add_theme_constant_override("margin_bottom", UIStyle.PAD_WINDOW)
	body.add_child(margin)

	var text := RichTextLabel.new()
	text.bbcode_enabled = false
	text.scroll_active = true
	text.selection_enabled = true
	text.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	text.fit_content = false
	text.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	text.size_flags_vertical = Control.SIZE_EXPAND_FILL
	text.add_theme_color_override("default_color", UIStyle.TEXT_PRIMARY)
	text.text = "\n".join(lines)
	margin.add_child(text)

	add_child(window)
	WindowResizeHandles.install(window)
	_windows[key] = window
	return window

func _ensure_economy_overview_window() -> Window:
	var key := "economy_overview"
	if _windows.has(key):
		return _windows[key]

	var window: Window = EconomyOverviewWindow.new()
	window.simulation_node = _scene_root.get_node_or_null("SimulationNode")
	add_child(window)
	WindowResizeHandles.install(window)
	window.hide()
	_windows[key] = window
	return window

func _open_window(window: Window) -> void:
	if not window.has_meta("opened_once"):
		UIStyle.popup_persistent_window(window)
		window.set_meta("opened_once", true)
	else:
		window.show()
		window.grab_focus()

func _build_pause_menu() -> void:
	_pause_menu = PauseMenu.new()
	add_child(_pause_menu)
	_pause_menu.build([
		["Resume", PauseMenu.RESUME, ""],
		["Save", ActionId.FILE_SAVE, ""],
		["Load", ActionId.FILE_LOAD, ""],
		["Options", ActionId.FILE_OPTIONS, ""],
		["Main Menu", ActionId.FILE_MAIN_MENU, "Main Menu"],
		["Quit", ActionId.FILE_QUIT, "Quit"],
	])
	_pause_menu.action_requested.connect(_on_pause_action)

## Whether the gameplay pause menu is up; input then takes only Esc.
func is_pause_menu_open() -> bool:
	return _pause_menu != null and _pause_menu.visible

## Whether the pause menu, Options or the save browser covers the game; the camera then stays put.
func is_overlay_open() -> bool:
	var browser := get_node_or_null(SaveBrowser.NODE_NAME)
	return (is_pause_menu_open() or (_options_menu != null and _options_menu.is_open())
		or (browser != null and browser.is_open()))

## Opens the pause menu and stops the clock, or closes it and restarts the clock at its speed.
func toggle_pause_menu() -> void:
	if _pause_menu == null:
		return
	var input := _scene_root.get_node_or_null("InputManager")
	if _pause_menu.visible:
		_pause_menu.hide()
		if input:
			input.set_simulation_speed(_resume_speed)
		return
	_resume_speed = input.simulation_speed() if input else 0.0
	if input:
		input.set_simulation_speed(0.0)
	_pause_menu.show()

# Save and Options open over the menu; Load replaces the city, so the menu closes first.
func _on_pause_action(id: int) -> void:
	if id == PauseMenu.RESUME or id == ActionId.FILE_LOAD:
		toggle_pause_menu()
	if id != PauseMenu.RESUME:
		_on_file_menu_pressed(id)

func _open_options_menu() -> void:
	if not _options_menu:
		_options_menu = OptionsMenu.new()
		add_child(_options_menu)
	_options_menu.popup_options(OptionsMenu.CONTEXT_GAMEPLAY)

func _detect_scene_kind() -> String:
	var simulation_node := _scene_root.get_node_or_null("SimulationNode")
	if simulation_node:
		if simulation_node.has_method("is_asset_editor_mode") and simulation_node.is_asset_editor_mode():
			return SCENE_ASSET_EDITOR
		if simulation_node.has_method("is_world_editor_mode") and simulation_node.is_world_editor_mode():
			return SCENE_WORLD_EDITOR
	return SCENE_GAMEPLAY

func _about_lines() -> Array[String]:
	if scene_kind == SCENE_WORLD_EDITOR:
		return [
			"Metrum Rise World Editor",
			"",
			"Terrain-first blank-world authoring shell backed by the",
			"shared Rust SimulationNode runtime and WorldDefinition assets.",
			"",
			"This top menu is shared across gameplay and editor shells."
		]
	return [
		"Metrum Rise",
		"",
		"Large-scale city simulation with a Rust simulation backend",
		"loaded into a Godot 4 frontend through GDExtension.",
		"",
		"This top menu is shared across gameplay and editor shells."
	]
