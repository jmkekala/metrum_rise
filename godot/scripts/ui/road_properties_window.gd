# SPDX-License-Identifier: GPL-3.0-or-later

## Road inspection and in-place edits. Screen sides follow the camera, while
## the selection and road type library keep each road's drawn direction.
extends Node

const UIStyle = preload("res://scripts/ui/ui_style.gd")
const RoadTypeText = preload("res://scripts/ui/road_type_text.gd")
const RoadReasonText = preload("res://scripts/ui/road_reason_text.gd")
const Card = preload("res://scripts/ui/building_card.gd")
const Controls = preload("res://scripts/ui/road_card_controls.gd")
const Plan = preload("res://scripts/ui/road_card_plan.gd")
const SceneLighting = preload("res://scripts/core/scene_lighting.gd")
const RoadWidthStepper = preload("res://scripts/ui/road_width_stepper.gd")
const SpeedSignPicker = preload("res://scripts/ui/speed_sign_picker.gd")
const SPEED_SETTLE_S := 0.4
const CUSTOM_LAYOUT := "Custom road"
const PARKING_LEFT := 1
const PARKING_RIGHT := 2
const SHEET_WIDTH := 340
const FLIP_MARGIN := 0.15
const NIGHT_SUN_DEG := 2.0

var _simulation_node: Node
var _select_tool: Node
var _window: Window
var _parts: Dictionary
var _body: Control
var _controls := Controls.new()
var _night: bool
var _plan := Plan.new()
var _settings := VBoxContainer.new()
var _name_label: Label
var _warning_label := Label.new()
var _buildings: Button
var _class_buttons: Array[Button]
var _change_button: Button
var _change_box := VBoxContainer.new()
var _type_grid := GridContainer.new()
var _type_scroll := ScrollContainer.new()
var _types: Array[Dictionary] = []
var _choice: Dictionary = {}
var _choice_name: Label
var _figures: Label
var _cancel_button: Button
var _apply_button: Button
var _parking_row: Control
var _parking_checks: Dictionary = {}
var _sidewalk_row: Control
var _sidewalk_steppers: Array[RoadWidthStepper] = []
var _footpath_row: Control
var _footpath_stepper: RoadWidthStepper
var _cycling_row: Control
var _cycling_checks: Array[Button] = []
var _pending_width_edit: Array = []
var _speed_row: Control
var _speed_picker := SpeedSignPicker.new()
var _speed_timer := Timer.new()
var _demolish_dialog := ConfirmationDialog.new()
var _verdict: Dictionary = {}
var _speeds: Dictionary = {}
var _selected_edges: Array[int] = []
var _sections: Array[Dictionary] = []
var _lane_m: float
var _shared := false
var _rights := PackedVector3Array()
var _flips: Array[bool] = []
var _camera_right := Vector3.ZERO
var _hover_bit := 0

func setup(simulation_node: Node, select_tool: Node) -> void:
	_simulation_node = simulation_node
	_select_tool = select_tool

func _ready() -> void:
	set_process(false)
	_window = Window.new()
	_window.title = "Road Properties"
	_window.visible = false
	_window.close_requested.connect(_close_selection)
	UIStyle.keep_keyboard_with_game(_window)
	_parts = Card.build(_window, SHEET_WIDTH)
	_body = _window.get_child(0)
	_name_label = _parts.title
	_parts.subtitle.hide()
	var content: VBoxContainer = _parts.content
	content.add_child(_plan)
	var warning := StyleBoxFlat.new()
	warning.bg_color = Color("ffd20a")
	warning.content_margin_left = UIStyle.scaled_px(14)
	warning.content_margin_right = warning.content_margin_left
	warning.content_margin_top = UIStyle.scaled_px(6)
	warning.content_margin_bottom = warning.content_margin_top
	_warning_label.add_theme_stylebox_override("normal", warning)
	_warning_label.add_theme_color_override("font_color", Color("15191b"))
	_warning_label.add_theme_font_override("font", Card.FontSemiBold)
	UIStyle.set_font_size(_warning_label, 15)
	_warning_label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_warning_label.hide()
	content.add_child(_warning_label)
	for page in [_settings, _change_box]:
		page.add_theme_constant_override("separation", 0)
		content.add_child(page)
	_build_settings()
	_build_list()
	_demolish_dialog.title = "Remove buildings"
	_demolish_dialog.ok_button_text = "Apply"
	_demolish_dialog.confirmed.connect(_apply)
	_demolish_dialog.canceled.connect(_cancel_width_edit)
	_window.add_child(_demolish_dialog)
	add_child(_window)
	_body.minimum_size_changed.connect(_refit_visible, CONNECT_DEFERRED)
	_set_look()

func _build_settings() -> void:
	for side in 2:
		var bit := 1 << side
		var stepper := _stepper()
		stepper.changed.connect(_on_sidewalk_changed.bind(bit))
		_sidewalk_steppers.append(stepper)
		var cycle := _controls.toggle()
		cycle.toggled.connect(_on_cycling_toggled.bind(bit))
		_cycling_checks.append(cycle)
		var park := _controls.toggle()
		park.toggled.connect(_on_parking_toggled.bind(bit))
		_parking_checks[bit] = park
		for control: Control in [stepper, cycle, park]:
			control.mouse_entered.connect(_light_side.bind(bit))
			control.mouse_exited.connect(_light_side.bind(0))
	_sidewalk_row = _controls.sides(_settings, "Sidewalk", _sidewalk_steppers, true)
	var path := _controls.row(_settings, 36, false)
	path.alignment = BoxContainer.ALIGNMENT_CENTER
	path.add_theme_constant_override("separation", int(UIStyle.scaled_px(14)))
	path.add_child(_controls.label("Width"))
	_footpath_stepper = _stepper()
	_footpath_stepper.changed.connect(_on_width_changed.bind("footpath_width_m"))
	path.add_child(_footpath_stepper)
	_footpath_row = path.get_parent()
	_cycling_row = _controls.sides(_settings, "Cycling", _cycling_checks)
	_parking_row = _controls.sides(_settings, "Parking", _parking_checks.values())
	_speed_picker.base_height = 40
	_speed_picker.custom_minimum_size.x = UIStyle.scaled_px(96)
	_speed_picker.value_changed.connect(func(_kmh: float): _speed_timer.start())
	_speed_row = _controls.setting(_settings, "Speed limit", _speed_picker, 48)
	_speed_timer.one_shot = true
	_speed_timer.wait_time = SPEED_SETTLE_S
	_speed_timer.timeout.connect(_apply_speed)
	add_child(_speed_timer)
	_class_buttons = _controls.segments(_settings, ["Road", "Bridge", "Tunnel"], _on_class_button_pressed)
	_buildings = _controls.toggle()
	_buildings.toggled.connect(_on_buildings_toggled)
	_controls.setting(_settings, "Buildings along it", _buildings)
	_change_button = _controls.button("Change road type")
	_change_button.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_change_button.pressed.connect(_open_types)
	_controls.row(_settings, 0, true, 10, 8).add_child(_change_button)

func _stepper() -> RoadWidthStepper:
	var stepper := RoadWidthStepper.new()
	stepper.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	stepper.add_theme_constant_override("separation", 0)
	stepper._minus.text = "−"
	for button in [stepper._minus, stepper._plus]:
		_controls.style_button(button, 17)
		button.custom_minimum_size = UIStyle.scaled_vector2(Vector2(24, 24))
		button.mouse_filter = Control.MOUSE_FILTER_PASS
	_controls.style_label(stepper._value, true)
	stepper._value.custom_minimum_size.x = UIStyle.scaled_px(52)
	return stepper

func _build_list() -> void:
	_change_box.hide()
	_type_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	_type_scroll.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_controls.row(_change_box, 0, true, 10).add_child(_type_scroll)
	_type_grid.columns = 4
	_type_grid.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	for axis in ["h", "v"]:
		_type_grid.add_theme_constant_override(axis + "_separation", int(UIStyle.scaled_px(8)))
	_type_scroll.add_child(_type_grid)
	var info := _controls.row(_change_box, 0, false, 8, 2)
	_choice_name = _controls.label("", true)
	_choice_name.clip_text = true
	_choice_name.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_choice_name.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	info.add_child(_choice_name)
	_figures = _controls.label("")
	info.add_child(_figures)
	var actions := _controls.row(_change_box, 0, false, 9, 8)
	actions.add_theme_constant_override("separation", int(UIStyle.scaled_px(8)))
	_cancel_button = _controls.button("Cancel")
	_cancel_button.pressed.connect(_cancel_type)
	_apply_button = _controls.button("Apply")
	_apply_button.set_meta("primary", true)
	_apply_button.size_flags_stretch_ratio = 1.6
	_apply_button.pressed.connect(_on_apply_pressed)
	for button in [_cancel_button, _apply_button]:
		button.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		actions.add_child(button)

func _set_look() -> void:
	_night = SceneLighting.current_sun_elevation_deg < NIGHT_SUN_DEG
	var look := Card.look_for("utility", _night)
	Card.set_look(_parts, look)
	_controls.set_look(look)
	_speed_picker.track_ink = look.text
	_mark_type_tiles()

func _process(_delta: float) -> void:
	if _night != (SceneLighting.current_sun_elevation_deg < NIGHT_SUN_DEG):
		_set_look()
	var camera := get_viewport().get_camera_3d()
	if camera and Input.get_mouse_button_mask() == 0 and camera.global_basis.x != _camera_right:
		_update_view(camera.global_basis.x)

# Cache the tangent of the segment under the click, even on a hairpin.
func _road_right(points: PackedVector3Array, camera: Camera3D, click: Vector2) -> Vector3:
	var closest := INF
	var right := Vector3.ZERO
	for i in range(1, points.size()):
		var a := points[i - 1]
		var b := points[i]
		var normal := Vector3(a.z - b.z, 0, b.x - a.x)
		if normal.is_zero_approx():
			continue
		if not camera:
			return normal.normalized()
		if camera.is_position_behind(a) and camera.is_position_behind(b):
			continue
		var at := Geometry2D.get_closest_point_to_segment(click, camera.unproject_position(a), camera.unproject_position(b))
		var distance := click.distance_squared_to(at)
		if distance < closest:
			right = normal.normalized()
			closest = distance
	return right

func _update_view(right: Vector3, opening_from := -1) -> void:
	_camera_right = right
	var changed := opening_from >= 0
	for i in range(maxi(0, opening_from), _rights.size()):
		var dot := right.dot(_rights[i])
		if opening_from >= 0 or absf(dot) > FLIP_MARGIN:
			changed = changed or _flips[i] != (dot < 0)
			_flips[i] = dot < 0
	if not changed:
		return
	_plan.flipped = _flips[0]
	var opposite := {}
	for i in range(1, _flips.size()):
		if _flips[i] != _flips[0]:
			opposite[_selected_edges[i]] = true
	if _select_tool and _select_tool.has_method("set_opposite_edges"):
		_select_tool.set_opposite_edges(opposite)
	if opening_from < 0:
		_refresh_parking()
		_refresh_widths()
		_light_side(_hover_bit)
		if _change_box.visible:
			for tile in _type_grid.get_children():
				tile.get_child(0).flipped = _flips[0]

func _road_bit(bit: int, index := 0) -> int:
	return 3 - bit if bit and _flips[index] else bit

func show_for_edges(edge_indices: Array[int], screen_pos := Vector2.ZERO) -> void:
	_cancel_width_edit()
	# A drag extends the selection. Keep the original clicks and their frozen sides.
	var extending := not _selected_edges.is_empty() and edge_indices.size() == _selected_edges.size() + 1 \
		and _selected_edges == edge_indices.slice(0, -1) and Input.get_mouse_button_mask() != 0
	_selected_edges = edge_indices.duplicate()
	if _selected_edges.is_empty():
		close_window()
		return
	var camera := get_viewport().get_camera_3d()
	if not extending:
		_rights.clear()
	else:
		screen_pos = get_viewport().get_mouse_position()
	var start := _rights.size()
	_flips.resize(_selected_edges.size())
	for i in range(start, _selected_edges.size()):
		var points: PackedVector3Array = _simulation_node.get_edge_geometry_3d(_selected_edges[i])
		_rights.append(_road_right(points, camera, screen_pos))
	_update_view(_camera_right if extending else (camera.global_basis.x if camera else Vector3.ZERO), start)
	if _night != (SceneLighting.current_sun_elevation_deg < NIGHT_SUN_DEG):
		_set_look()
	_refresh()
	if not _window.visible:
		_fit_content()
		UIStyle.place_window_near_cursor(_window, screen_pos, get_viewport())
	_window.show()
	set_process(true)

func close_window() -> void:
	set_process(false)
	_light_side(0)
	_selected_edges.clear()
	_cancel_width_edit()
	if _window:
		_demolish_dialog.hide()
		_window.hide()

func _light_side(bit: int) -> void:
	_hover_bit = bit
	if _select_tool and _select_tool.has_method("light_side"):
		_select_tool.light_side(_road_bit(bit))

func _close_selection() -> void:
	if _select_tool:
		_select_tool.clear_selection()
	close_window()

func _refit_visible() -> void:
	if _window.visible:
		_fit_content()

func _fit_content() -> void:
	_window.size = Vector2i(_body.get_combined_minimum_size().ceil())
	UIStyle.keep_window_bottom_on_screen(_window, get_viewport())

func refresh_types() -> void:
	if _window and _window.visible:
		_refresh()

func _refresh() -> void:
	if _selected_edges.is_empty() or not _simulation_node:
		return
	var library: Dictionary = _simulation_node.get_road_types()
	_lane_m = _simulation_node.get_lane_width()
	_speeds = library.get("speeds", {})
	for stepper in _sidewalk_steppers:
		stepper.grid = library.get("sidewalk_widths", {})
	_footpath_stepper.grid = library.get("footpath_widths", {})
	_sections.clear()
	_shared = true
	var all_disabled := true
	var all_forbidden := true
	var current_class: int = _simulation_node.get_edge_class(_selected_edges[0])
	for edge in _selected_edges:
		var section: Dictionary = _simulation_node.get_edge_cross_section(edge)
		if not section.has("footpath_width_m") and _simulation_node.has_method("get_road_pocket"):
			for end in 2:
				var pocket: Dictionary = _simulation_node.get_road_pocket(edge, end)
				if pocket.get("has_pocket", false):
					section["end_turns" if end else "start_turns"] = {"left": pocket.left, "right": pocket.right}
		if not _sections.is_empty() and _shared:
			_shared = _same_layout(_sections[0], section)
		_sections.append(section)
		all_disabled = all_disabled and section.get("editable", false) and int(section.get("sidewalks", 0)) == 0
		all_forbidden = all_forbidden and _simulation_node.get_no_building_spawn(edge)
		if current_class != _simulation_node.get_edge_class(edge):
			current_class = -1
	_buildings.disabled = all_disabled
	_buildings.modulate.a = 0.4 if all_disabled else 1.0
	_buildings.set_pressed_no_signal(not all_forbidden)
	for i in _class_buttons.size():
		_class_buttons[i].set_pressed_no_signal(i == current_class)
	var first := _sections[0]
	_types.clear()
	_name_label.text = CUSTOM_LAYOUT
	for type: Dictionary in library.get("types", []):
		if type.get("usable", false):
			_types.append(type)
			if type.id == first.get("road_type", ""):
				_name_label.text = type.name
	if _sections.size() > 1:
		_name_label.text = "%d roads" % _sections.size()
	elif first.has("footpath_width_m") and int(first.get("cycling", 0)) != 0:
		_name_label.text = "Walking and cycling path"
	_refresh_parking()
	_refresh_widths()
	_refresh_speed()
	_show_settings()

func _same_layout(a: Dictionary, b: Dictionary) -> bool:
	for key in ["fwd_lanes", "bkw_lanes", "median_style", "median_width", "parking", "sidewalks",
			"sidewalk_left_m", "sidewalk_right_m", "cycling", "footpath_width_m", "start_turns", "end_turns"]:
		if a.get(key) != b.get(key):
			return false
	return true

func _show_settings() -> void:
	_change_box.hide()
	_settings.show()
	_choice = {}
	_verdict = {}
	_apply_button.disabled = true
	_apply_button.text = "Apply"
	_plan.visible = _shared
	if _shared:
		_plan.setup(_sections[0], _lane_m)
	_warning_label.text = ""
	if _selected_edges.size() == 1:
		var edge_idx := _selected_edges[0]
		var geometry = _simulation_node.get_edge_geometry_3d(edge_idx)
		if geometry.size() >= 2:
			var p0 = geometry[0]
			var p1 = geometry[-1]
			var h0 = _simulation_node.get_height_at(Vector2(p0.x, p0.z))
			var h1 = _simulation_node.get_height_at(Vector2(p1.x, p1.z))
			var midpoint = geometry[geometry.size() / 2]
			var h_mid = _simulation_node.get_height_at(Vector2(midpoint.x, midpoint.z))
			if p0.y > h0 + 1.0 and p1.y > h1 + 1.0:
				if midpoint.y < h_mid + 2.0:
					_warning_label.text = "Warning: Bridge may clash with terrain!"
			elif p0.y < h0 - 1.0 and p1.y < h1 - 1.0:
				if midpoint.y > h_mid - 2.0:
					_warning_label.text = "Warning: Tunnel might be above surface!"
	_warning_label.visible = not _warning_label.text.is_empty()
	_refit_visible.call_deferred()

func _cancel_type() -> void:
	_select_tool.show_demolition({})
	_show_settings()

func _open_types() -> void:
	_settings.hide()
	_change_box.show()
	_warning_label.hide()
	_choice_name.text = _name_label.text if _shared else ""
	_figures.text = ""
	for tile in _type_grid.get_children():
		_type_grid.remove_child(tile)
		tile.queue_free()
	for type in _types:
		if _shared and type.id == _sections[0].get("road_type", ""):
			_describe_choice(type)
		var tile := Button.new()
		tile.focus_mode = Control.FOCUS_NONE
		tile.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
		tile.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		tile.custom_minimum_size.y = UIStyle.scaled_px(62)
		tile.tooltip_text = RoadTypeText.picker_text(type)
		tile.pressed.connect(_choose.bind(type))
		_type_grid.add_child(tile)
		var art := Plan.new(true)
		art.setup(type, _lane_m)
		art.flipped = _flips[0]
		tile.add_child(art)
		art.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT, Control.PRESET_MODE_MINSIZE, int(UIStyle.scaled_px(2)))
	var rows := mini(3, ceili(_types.size() / 4.0))
	_type_scroll.custom_minimum_size.y = rows * UIStyle.scaled_px(62) + maxi(0, rows - 1) * UIStyle.scaled_px(8)
	_type_scroll.scroll_vertical = 0
	_mark_type_tiles()

func _mark_type_tiles() -> void:
	var look := Card.look_for("utility", _night)
	for tile: Button in _type_grid.get_children():
		var selected: bool = tile.get_child(0).section == _choice
		for state in ["normal", "hover", "pressed"]:
			var frame := StyleBoxFlat.new()
			frame.bg_color = look.text if selected else (Color.TRANSPARENT if state == "normal" else look.ink)
			tile.add_theme_stylebox_override(state, frame)

func _describe_choice(type: Dictionary) -> void:
	_choice = type
	_choice_name.text = type.name
	_figures.text = "%s m wide" % str(snappedf(type.total_m, 0.01))
	if not type.has("footpath_width_m"):
		_figures.text += ", %d km/h" % type.speed_kmh

func _choose(type: Dictionary) -> void:
	_describe_choice(type)
	_plan.setup(type, _lane_m)
	_plan.show()
	_mark_type_tiles()
	show_verdict(_select_tool.callv("preview_selected_edge_cross_section", _type_arguments(type)))

func _refresh_parking() -> void:
	_parking_row.visible = _sections.any(func(section): return not section.has("footpath_width_m"))
	for bit: int in _parking_checks:
		var on := true
		for i in _sections.size():
			if not (int(_sections[i].get("parking", 0)) & _road_bit(bit, i)):
				on = false
				break
		_parking_checks[bit].set_pressed_no_signal(on)

func _on_sidewalk_changed(width_m: float, bit: int) -> void:
	_on_width_changed(width_m, "sidewalk_left_m" if _road_bit(bit) == 1 else "sidewalk_right_m")

func _refresh_widths() -> void:
	_sidewalk_row.hide()
	_footpath_row.hide()
	_cycling_row.hide()
	if _selected_edges.size() != 1:
		return
	var section: Dictionary = _sections[0]
	var cycling := int(section.get("cycling", 0))
	for side in range(2):
		_cycling_checks[side].set_pressed_no_signal((cycling & _road_bit(1 << side)) != 0)
	_cycling_row.visible = section.has("footpath_width_m") or int(section.get("sidewalks", 0)) != 0
	if section.has("footpath_width_m"):
		_footpath_stepper.set_width_no_signal(float(section["footpath_width_m"]))
		_footpath_row.show()
		return
	if not bool(section.get("editable", false)):
		return
	var sides := int(section.get("sidewalks", 0))
	var widths := RoadTypeText.sidewalk_width_pair(section)
	_sidewalk_row.show()
	for side in range(2):
		var bit := _road_bit(1 << side)
		_sidewalk_steppers[side].set_width_no_signal(widths[bit - 1] if sides & bit else 0.0)

func _on_width_changed(width_m: float, field: String) -> void:
	if _selected_edges.size() != 1 or _select_tool == null:
		return
	var section: Dictionary = _simulation_node.get_edge_cross_section(_selected_edges[0])
	section[field] = width_m
	_edit_section(section, "The width could not change")

# A walkway has cycling on one side at most: turning one side on turns the other off.
func _on_cycling_toggled(on: bool, side_bit: int) -> void:
	if _selected_edges.size() != 1 or _select_tool == null:
		return
	var section: Dictionary = _simulation_node.get_edge_cross_section(_selected_edges[0])
	side_bit = _road_bit(side_bit)
	var others := 0 if section.has("footpath_width_m") else int(section.get("cycling", 0)) & ~side_bit
	section["cycling"] = others | (side_bit if on else 0)
	_edit_section(section, "Cycling could not change")

# Asks Rust's verdict on the selected road as `section` and applies it, or says why not.
func _edit_section(section: Dictionary, refusal: String) -> void:
	var args := _type_arguments(section)
	var verdict: Dictionary = _select_tool.callv("preview_selected_edge_cross_section", args)
	if not bool(verdict.get("is_valid", false)):
		_refresh_widths()
		_warning_label.text = RoadReasonText.text(verdict, refusal)
		_warning_label.show()
		return
	_pending_width_edit = args
	_verdict = verdict
	_on_apply_pressed()

func _cancel_width_edit() -> void:
	if _pending_width_edit.is_empty():
		return
	_pending_width_edit.clear()
	_verdict = {}
	_select_tool.show_demolition({})
	_refresh_widths()

# The first selected car road's limit on the sign; hidden when only walkways are selected.
func _refresh_speed() -> void:
	_speed_timer.stop()
	var speed := 0
	for section in _sections:
		if not section.has("footpath_width_m"):
			speed = int(section.get("speed_kmh", 0))
			if speed > 0:
				break
	_speed_row.visible = speed > 0
	_speed_picker.values = PackedInt32Array(_speeds.get("kmh", PackedInt32Array()))
	if speed > 0:
		_speed_picker.set_value_no_signal(speed)

func _apply_speed() -> void:
	if _select_tool == null or not _select_tool.has_method("set_selected_edge_speed"):
		return
	var choosing := _change_box.visible
	var pending := _choice if not _apply_button.disabled or _warning_label.visible else {}
	var result: Dictionary = _select_tool.set_selected_edge_speed(int(_speed_picker.value))
	_refresh()
	if choosing and not _selected_edges.is_empty():
		_open_types()
		if not pending.is_empty():
			_choose(pending)
	var refused := int(result.get("refused", 0))
	if refused > 0:
		_warning_label.text = RoadReasonText.text(result.get("verdict", {}), "%d road(s) refused the speed limit" % refused)
		_warning_label.show()

func _on_parking_toggled(enabled: bool, side_bit: int) -> void:
	if _select_tool == null or not _select_tool.has_method("set_selected_edge_parking_side"):
		return
	var result: Dictionary = _select_tool.set_selected_edge_parking_side(_road_bit(side_bit), enabled)
	_refresh()
	var refused := int(result.get("refused", 0))
	if refused > 0:
		_warning_label.text = RoadReasonText.text(result.get("verdict", {}), "%d road(s) refused the parking lane" % refused)
		_warning_label.show()

# The in-place arguments for `type`: lanes, median, kerbside parking, then speed, sidewalks, zoning
# street lights, widths and gravel (`RoadTypeText.tool_attributes`: a walkway sends the built-ins').
func _type_arguments(type: Dictionary) -> Array:
	return [int(type.get("fwd_lanes", 0)), int(type.get("bkw_lanes", 0)), int(type.get("median_style", 0)),
		float(type.get("median_width", 0.0)), int(type.get("parking", 0))] + RoadTypeText.tool_attributes(type, _speeds)

## Shows Rust's verdict on the picked type and enables Apply when it accepts it; Apply shows the
## cost difference Rust charges ("Apply (+1,230)").
func show_verdict(verdict: Dictionary) -> void:
	_warning_label.hide()
	_verdict = verdict
	var ready := bool(verdict.get("is_valid", false))
	_apply_button.disabled = not ready
	var cost := roundi(float(verdict.get("cost_delta", 0.0))) if ready else 0
	_apply_button.text = "Apply (+%s)" % UIStyle.thousands(cost) if cost > 0 else "Apply"
	if not ready:
		_warning_label.text = RoadReasonText.text(verdict, "This road cannot change its type")
		_warning_label.show()

## The confirmation Apply asks for, or "" when the change demolishes nothing.
func demolition_text() -> String:
	var count := int(_verdict.get("buildings_removed", 0))
	if count <= 0:
		return ""
	# Rust's `demolition_permanent`: buildings on built parcels come back with Ctrl+Z (`PARCEL-10`),
	# a lot's do not.
	var permanent := bool(_verdict.get("demolition_permanent", true))
	return "Apply removes %d building%s.%s" % [count, "" if count == 1 else "s",
		" This cannot be undone." if permanent else ""]

func _on_apply_pressed() -> void:
	var question := demolition_text()
	if question.is_empty():
		_apply()
		return
	_demolish_dialog.dialog_text = question
	_demolish_dialog.popup_centered()

# Commits the picked type on the selection (after the confirmation when it demolishes).
func _apply() -> void:
	if not _pending_width_edit.is_empty():
		var refused: int = _select_tool.callv("set_selected_edge_cross_section", _pending_width_edit)
		_pending_width_edit.clear()
		_refresh()
		if refused > 0:
			_warning_label.text = "The road could not change"
			_warning_label.show()
		return
	var type := _choice
	if not type.is_empty() and _select_tool and _select_tool.has_method("set_selected_edge_cross_section"):
		var refused: int = _select_tool.callv("set_selected_edge_cross_section", _type_arguments(type))
		_refresh()
		if refused > 0:
			_warning_label.text = "%d road(s) refused the change" % refused
			_warning_label.show()

func _on_class_button_pressed(class_index: int) -> void:
	if _select_tool and _select_tool.has_method("set_selected_edge_class"):
		_select_tool.set_selected_edge_class(class_index)
	_refresh()

func _on_buildings_toggled(enabled: bool) -> void:
	if _select_tool and _select_tool.has_method("set_selected_edge_no_building_spawn"):
		_select_tool.set_selected_edge_no_building_spawn(not enabled)
