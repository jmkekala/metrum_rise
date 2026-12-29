# SPDX-License-Identifier: GPL-3.0-or-later

## Procedurally built HUD — all UI panels, buttons, and overlays constructed at runtime.
##
## Rust methods called: set_simulation_speed(), undo_action(),
##   get_growth_overview(), get_treasury_balance(), get_agent_count()
## No scene file for the UI; every control is created in _ready() and helper functions.
extends CanvasLayer

const TopStatusBar = preload("res://scripts/ui/top_status_bar.gd")
const CityPhone = preload("res://scripts/ui/city_phone.gd")
const BuildMenu = preload("res://scripts/ui/build_menu/build_menu.gd")
const RoadPropertiesWindow = preload("res://scripts/ui/road_properties_window.gd")
const JunctionWindow = preload("res://scripts/ui/junction_window.gd")
const RoadBuilderWindow = preload("res://scripts/ui/road_builder/road_builder_window.gd")
const UIStyle = preload("res://scripts/ui/ui_style.gd")
const CheckIcons = preload("res://scripts/ui/check_icons.gd")
const ViewLegend = preload("res://scripts/ui/view_legend.gd")


## The bottom menu's distance from the screen's edge.
const MENU_BOTTOM_MARGIN := 16.0
## How much of the city round a place the phone shows.
const PLACE_RADIUS_M := 60.0
## The phone does not ring while the clock runs faster.
const MOST_RINGING_SPEED := 8.0

@onready var input_manager = $"../InputManager"
@onready var road_tool = $"../RoadTool"
@onready var simulation_node = $"../SimulationNode"

var _top_status: TopStatusBar
## The city's phone.
var city_phone: CityPhone
var _does_deed := false
## The open map view's legend.
var view_legend: ViewLegend
## The bottom menu.
var build_menu: BuildMenu
## The road builder window (`ROAD-101`).
var road_builder: RoadBuilderWindow
var road_properties_panel: Node
var junction_window: Node
var clock_label: Label
var city_status_panel: Control
var demand_meter: Control
var _display_day: int = -1
var _display_minute_of_day: int = -1
var _display_speed: float = -1.0
var _display_treasury: float = INF
var _display_agent_count: int = -1


func _ready():
	CheckIcons.install()
	_build_ui()
	_build_auxiliary_windows()
	_refresh_clock_display(true)
	_refresh_city_status_display()
	set_sim_speed_display(0.0)

func _process(_delta):
	_refresh_clock_display(false)
	_refresh_city_status_display()

func _build_ui():
	# Foolproof method for Godot 4 programmatic UI: Full screen root, push to bottom
	var root = Control.new()
	add_child(root)
	root.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	root.mouse_filter = Control.MOUSE_FILTER_IGNORE
	view_legend = ViewLegend.new()
	view_legend.simulation_node = simulation_node
	root.add_child(view_legend)
	var terrain := get_node_or_null("../Terrain")
	if terrain != null:
		terrain.overlay_mode_changed.connect(view_legend.show_view)
	# Under the menu: it comes up from behind it.
	city_phone = CityPhone.new()
	city_phone.to_do.simulation_node = simulation_node
	root.add_child(city_phone)

	var bottom := MarginContainer.new()
	bottom.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	bottom.mouse_filter = Control.MOUSE_FILTER_IGNORE
	bottom.add_theme_constant_override("margin_bottom", int(UIStyle.scaled_px(MENU_BOTTOM_MARGIN)))
	root.add_child(bottom)
	build_menu = BuildMenu.new()
	build_menu.alignment = BoxContainer.ALIGNMENT_END
	build_menu.setup(input_manager, road_tool)
	bottom.add_child(build_menu)
	city_phone.keep_clear = [build_menu.panel, build_menu.strip, build_menu.bar]
	city_phone.may_ring = func() -> bool: return _display_speed <= MOST_RINGING_SPEED
	city_phone.is_loading = func() -> bool: return not input_manager.is_world_ready()
	city_phone.place_chosen.connect(_look_at)
	city_phone.deed_chosen.connect(_do_deed)
	city_phone.economy_pressed.connect(func() -> void: $"../TopMenu".open_economy())

	_top_status = TopStatusBar.new()
	root.add_child(_top_status)
	_top_status.build(input_manager)
	clock_label = _top_status.clock_label
	city_status_panel = _top_status.city_status_panel
	demand_meter = _top_status.demand_meter
	demand_meter.pressed.connect(toggle_city_phone.bind(CityPhone.View.CITY))
	_top_status.phone_button.pressed.connect(func() -> void: toggle_city_phone())
	_top_status.phone_light.is_on = city_phone.has_news

func _build_auxiliary_windows() -> void:
	road_properties_panel = RoadPropertiesWindow.new()
	add_child(road_properties_panel)
	if road_properties_panel.has_method("setup"):
		road_properties_panel.setup(simulation_node, input_manager.select_tool)
	junction_window = JunctionWindow.new()
	junction_window.setup(simulation_node, input_manager.select_tool)
	add_child(junction_window)
	road_builder = RoadBuilderWindow.new()
	road_builder.setup(simulation_node)
	add_child(road_builder)
	build_menu.attach_road_builder(road_builder)
	road_builder.road_types_changed.connect(_on_road_types_changed)

## Lists the road types again after a library edit (`ROAD-101`, the road builder calls it) and
## re-picks the tool's type, so an edited type draws its new layout from the next stroke on.
func refresh_road_types() -> void:
	build_menu.refresh_road_types()
	if road_tool:
		road_tool.reload_road_type()
	if road_properties_panel:
		road_properties_panel.refresh_types()

# The road builder wrote the library: everything listing types refreshes, and a type it just
# created becomes the road tool's, ready to draw.
func _on_road_types_changed(created_id: String) -> void:
	refresh_road_types()
	if not created_id.is_empty():
		build_menu.pick_in("roads", "type:" + created_id)

## Shows the road properties panel for one or more selected edges.
## When multiple edges are selected the warning is suppressed and the
## "No buildings" checkbox reflects whether ALL selected edges have the flag set.
func show_road_properties_multi(edge_indices: Array, screen_pos: Vector2 = Vector2.ZERO):
	if edge_indices.is_empty():
		return
	if road_properties_panel and road_properties_panel.has_method("setup"):
		road_properties_panel.setup(simulation_node, input_manager.select_tool)
	if road_properties_panel and road_properties_panel.has_method("show_for_edges"):
		road_properties_panel.show_for_edges(edge_indices, screen_pos)

func hide_road_properties():
	if road_properties_panel and road_properties_panel.has_method("close_window"):
		road_properties_panel.close_window()

## Shows the Junction window (turn pockets, `ROAD-95`) for junction `node_id`, clicked at
## `screen_pos`.
func show_junction_window(node_id: int, screen_pos: Vector2 = Vector2.ZERO) -> void:
	if junction_window:
		junction_window.show_for_node(node_id, screen_pos)

## Hides the Junction window.
func hide_junction_window() -> void:
	if junction_window:
		junction_window.close_window()

func _refresh_clock_display(force: bool):
	if not clock_label or not simulation_node:
		return
	var day := int(simulation_node.get_current_day())
	var minute_of_day := int(simulation_node.get_current_minute_of_day())
	if not force and day == _display_day and minute_of_day == _display_minute_of_day:
		return
	_display_day = day
	_display_minute_of_day = minute_of_day
	var hours := minute_of_day / 60
	var minutes := minute_of_day % 60
	clock_label.text = "Day %d %02d:%02d" % [day, hours, minutes]
	_refresh_demand_display()

func _refresh_demand_display() -> void:
	if not demand_meter or not simulation_node:
		return
	var growth: Dictionary = simulation_node.get_growth_overview()
	demand_meter.set_growth(growth)
	if city_phone.is_open:
		city_phone.set_growth(growth)

func _refresh_city_status_display() -> void:
	if not city_status_panel or not simulation_node:
		return

	var treasury := float(simulation_node.get_treasury_balance())
	var agent_count := int(simulation_node.get_agent_count())
	if is_equal_approx(treasury, _display_treasury) and agent_count == _display_agent_count:
		return

	_display_treasury = treasury
	build_menu.set_money(treasury)
	_display_agent_count = agent_count
	if city_status_panel.has_method("set_stats"):
		city_status_panel.set_stats(treasury, agent_count)
	if city_phone.is_open:
		city_phone.set_stats(treasury, agent_count)

## Runs number key `digit` in the open menu; false when it is closed, so the digit keeps its global
## binding (zoning, terrain overlays).
func handle_number_key(digit: int) -> bool:
	return build_menu.number_key(digit)

## Closes the phone or the open menu, one per call; false when none was open, so Esc goes on
## to the pause menu.
func close_open_panel() -> bool:
	if city_phone.is_open:
		city_phone.close()
		return true
	return build_menu.close_panel()

## Tab, or a click on the demand bars: the city's phone, on `view`, or away again.
func toggle_city_phone(view := CityPhone.View.TO_DO) -> void:
	if city_phone.is_open and (view == CityPhone.View.TO_DO or city_phone.view == view):
		city_phone.close()
		return
	if not city_phone.fits():
		# What was opened last stays.
		build_menu.close()
	city_phone.open(view)
	if simulation_node:
		city_phone.set_stats(_display_treasury, _display_agent_count)
		city_phone.set_growth(simulation_node.get_growth_overview())

# The button under a row of the phone.
func _do_deed(row: Dictionary) -> void:
	var deed: Dictionary = row["deed"]
	if deed.has("window"):
		$"../TopMenu".open_economy()
		return
	if deed.has("page"):
		city_phone.close()
		build_menu.pick_in(deed["page"], deed["key"])
		return
	if _does_deed:
		return
	_does_deed = true
	var drive: Node = input_manager.drive_mode
	var is_off := false
	if deed["drive"] == "hearse":
		is_off = await drive.fetch_dead(row["dead"])
	else:
		is_off = await drive.collect_garbage(row["at"])
	if is_off:
		city_phone.close()
	else:
		city_phone.to_do.ask()
	_does_deed = false

# The place a row of the phone is about.
func _look_at(at: Vector3) -> void:
	var camera := get_viewport().get_camera_3d()
	if camera != null and camera.has_method("focus_on"):
		camera.focus_on(at, PLACE_RADIUS_M)

func set_sim_speed_display(speed: float):
	_display_speed = speed
	if _top_status:
		_top_status.mark_speed(speed)
