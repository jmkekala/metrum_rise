# SPDX-License-Identifier: GPL-3.0-or-later

## The economy window (docs/ui.md "Economy Overview"): a card of the inspectors' look under the bottom
## menu's bar, with a page each for budget, services, policy, population and education
## (`economy/`). It asks SimulationNode once a second while open and hands the pages what they show;
## a slider's change goes to the game at once.
extends Window

const GameSettings := preload("res://scripts/core/game_settings.gd")
const SceneLighting := preload("res://scripts/core/scene_lighting.gd")
const UIStyle := preload("res://scripts/ui/ui_style.gd")
const Look := preload("res://scripts/ui/build_menu/build_look.gd")
const Inspector := preload("res://scripts/ui/building_inspector.gd")
const Sheet := preload("res://scripts/ui/economy/sheet.gd")
const PAGES := {
	"Budget": ["budget", preload("res://scripts/ui/economy/budget_page.gd")],
	"Services": ["power", preload("res://scripts/ui/economy/services_page.gd")],
	"Policy": ["policy", preload("res://scripts/ui/economy/policy_page.gd")],
	"Population": ["population", preload("res://scripts/ui/economy/population_page.gd")],
	"Education": ["education", preload("res://scripts/ui/economy/education_page.gd")],
}
const LAYOUT_ID := "economy_window"
const WIDTH := 960.0
# The transparent margin the shadow falls on, and the least of a page that shows on a small screen.
const SHADOW := 10.0
const LEAST := 200.0
const REFRESH_S := 1.0

var simulation_node: Node
## How many closed days Budget, Services and Policy show.
var days := 7

var _page := "Budget"
var _pages: Dictionary[String, Control] = {}
var _tabs: Dictionary[String, Button] = {}
var _sheet: PanelContainer
var _bar: PanelContainer
var _scroll: ScrollContainer
var _overview := {}
var _elapsed := 0.0
var _night := false
# The UI scale the window is built for.
var _scale := 0.0


func _ready() -> void:
	title = "Economy"
	borderless = true
	transparent = true
	transparent_bg = true
	unresizable = true
	exclusive = false
	UIStyle.keep_keyboard_with_game(self)
	close_requested.connect(_on_close)
	visibility_changed.connect(_on_visibility_changed)
	_build()
	var layout := GameSettings.load_window_layout(LAYOUT_ID)
	if layout["has_position"]:
		position = layout["position"]
		set_meta(UIStyle.WINDOW_HAS_RESTORED_POSITION_META, true)
	refresh()


func _process(delta: float) -> void:
	if not visible:
		return
	if _night != _is_night():
		_dress()
	_elapsed += delta
	if _elapsed >= REFRESH_S:
		refresh()


## Opens the page `page`, one of PAGES.
func show_page(page: String) -> void:
	_page = page
	for name in _pages:
		_pages[name].visible = name == page
		_tabs[name].set_pressed_no_signal(name == page)
	_scroll.scroll_vertical = 0
	refresh()


## Asks the game for what the open page shows. Population and education read every resident, so each
## is asked for only while its page is open.
func refresh() -> void:
	_elapsed = 0.0
	if _scale != UIStyle.ui_scale():
		_build()
	if simulation_node != null:
		var page := _pages[_page]
		match _page:
			"Population": page.fill(simulation_node.get_population_overview())
			"Education": page.fill(simulation_node.get_education_overview(), int(simulation_node.get_schooling_warnings()["children"]))
			_:
				_overview = simulation_node.get_economy_overview()
				page.fill(_overview, _entries())
	_fit()


# The closed days shown, the newest last.
func _entries() -> Array:
	return _overview.get("history", []).slice(-days)


func _build() -> void:
	_scale = UIStyle.ui_scale()
	for old in get_children():
		if old is Control:
			remove_child(old)
			old.queue_free()
	var margin := MarginContainer.new()
	margin.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	margin.mouse_filter = Control.MOUSE_FILTER_IGNORE
	for side in ["left", "right", "top", "bottom"]:
		margin.add_theme_constant_override("margin_" + side, Sheet.px(SHADOW))
	add_child(margin)
	_sheet = PanelContainer.new()
	_sheet.theme_type_variation = "Sheet"
	margin.add_child(_sheet)
	var both := Sheet.down()
	_sheet.add_child(both)
	_bar = PanelContainer.new()
	_bar.theme_type_variation = "Bar"
	_bar.mouse_default_cursor_shape = Control.CURSOR_MOVE
	_bar.gui_input.connect(_on_bar_input)
	both.add_child(_bar)
	var buttons := Sheet.across()
	_bar.add_child(buttons)
	_scroll = ScrollContainer.new()
	_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	_scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	both.add_child(_scroll)
	var pages := MarginContainer.new()
	pages.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	pages.add_theme_constant_override("margin_bottom", Sheet.px(6.0))
	_scroll.add_child(pages)
	for name: String in PAGES:
		_tabs[name] = _tab(name)
		buttons.add_child(_tabs[name])
		var page: Control = PAGES[name][1].new()
		page.visible = name == _page
		page.size_flags_vertical = Control.SIZE_SHRINK_BEGIN
		pages.add_child(page)
		_pages[name] = page
		if "day_range" in page:
			page.day_range.show_days(days)
			page.day_range.chosen.connect(_on_days)
	_tabs[_page].set_pressed_no_signal(true)
	_pages["Services"].funding_chosen.connect(func(service: String, share: float) -> void:
		simulation_node.set_economy_service_funding(service, share))
	_pages["Policy"].value_chosen.connect(func(policy: String, value: float) -> void:
		simulation_node.set_economy_policy_value(policy, value))
	var close := Button.new()
	close.theme_type_variation = "BarClose"
	close.icon = Look.icon("close")
	close.expand_icon = true
	close.custom_minimum_size = Vector2.ONE * Sheet.px(44.0)
	close.size_flags_horizontal = Control.SIZE_EXPAND | Control.SIZE_SHRINK_END
	close.size_flags_vertical = Control.SIZE_SHRINK_BEGIN
	close.icon_alignment = HORIZONTAL_ALIGNMENT_CENTER
	close.focus_mode = Control.FOCUS_NONE
	close.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	close.texture_filter = CanvasItem.TEXTURE_FILTER_LINEAR_WITH_MIPMAPS
	close.pressed.connect(_on_close)
	buttons.add_child(close)
	_dress()


func _tab(name: String) -> Button:
	var tab := Button.new()
	tab.theme_type_variation = "Tab"
	tab.text = name
	tab.icon = Look.icon(PAGES[name][0])
	tab.expand_icon = true
	tab.icon_alignment = HORIZONTAL_ALIGNMENT_CENTER
	tab.vertical_icon_alignment = VERTICAL_ALIGNMENT_TOP
	tab.toggle_mode = true
	tab.focus_mode = Control.FOCUS_NONE
	tab.custom_minimum_size = Vector2(Sheet.px(96.0), Sheet.px(76.0))
	tab.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	tab.texture_filter = CanvasItem.TEXTURE_FILTER_LINEAR_WITH_MIPMAPS
	tab.pressed.connect(show_page.bind(name))
	return tab


func _is_night() -> bool:
	return SceneLighting.current_sun_elevation_deg < Inspector.NIGHT_SUN_DEG


func _dress() -> void:
	_night = _is_night()
	_sheet.theme = Sheet.theme(_night)
	for name in _pages:
		if "day_range" in _pages[name]:
			_pages[name].day_range.set_night(_night)


# As high as the page, or what the screen has room for under the bar, which stays where it is.
func _fit() -> void:
	var edges := Sheet.px(SHADOW) * 2
	var bar := _bar.get_combined_minimum_size().y
	var page := _pages[_page].get_combined_minimum_size().y + Sheet.px(6.0)
	var room := get_parent().get_viewport().get_visible_rect().size.y - maxf(position.y, 0.0) - edges - bar if is_inside_tree() else page
	size = Vector2i(Sheet.px(WIDTH) + edges, ceili(bar + minf(page, maxf(room, Sheet.px(LEAST)))) + edges)


func _on_days(chosen: int) -> void:
	days = chosen
	for name in _pages:
		if "day_range" in _pages[name]:
			_pages[name].day_range.show_days(days)
	refresh()


func _on_bar_input(event: InputEvent) -> void:
	if event is InputEventMouseMotion and (event.button_mask & MOUSE_BUTTON_MASK_LEFT) != 0:
		position += Vector2i(event.relative.round())
	elif event is InputEventMouseButton and event.button_index == MOUSE_BUTTON_LEFT and not event.pressed:
		_fit()


func _on_visibility_changed() -> void:
	if visible:
		refresh()


func _on_close() -> void:
	GameSettings.save_window_layout(LAYOUT_ID, size, position, true)
	hide()
