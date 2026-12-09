# SPDX-License-Identifier: GPL-3.0-or-later

## The parcel page's widgets (`PARCEL-13` round P13h, docs/parcels.md section 21.6): what a
## building that grows on parcels is, its doors with their checks, its plot on the five sample
## parcels and, for an asset that still carries an authored site, the action that drops it. It
## sits in the Site task, below the authored site's tools (which the new form does not show). This view builds and fills controls only; every value and
## every line comes from Rust through the controller (`parcel_page.gd`), which owns the actions.
extends RefCounted

const TaskPanels = preload("res://scripts/editors/asset_editor/task_panels.gd")
const PreviewGeometry = preload("res://scripts/editors/asset_editor/preview_geometry.gd")

const BAD_COLOR := Color(1.0, 0.45, 0.4)
const NOTE_COLOR := Color(0.95, 0.8, 0.4)

var root: VBoxContainer
var form_line: Label
var land_use: Label
var density: OptionButton
var level: SpinBox
var households: SpinBox
var profile: OptionButton
var workers: Label
var front: Label
var door_list: ItemList
var door_lines: VBoxContainer
var add_entrance: Button
var add_loading_door: Button
var mark_main: Button
var to_wall: Button
var delete_door: Button
var door_fields: VBoxContainer
var door_x: SpinBox
var door_z: SpinBox
var door_facing: SpinBox
var door_width: SpinBox
var door_checks: VBoxContainer
var facts_line: Label
var facts_button: Button
var plot_box: VBoxContainer
var show_plot: CheckButton
var need: Label
var plot_refusal: Label
var samples: Array[Button] = []
var sample_lines: VBoxContainer
var drop_box: VBoxContainer
var drop_what: Label
var drop_after: Label
var drop_button: Button
var _view: RefCounted

## Builds the page into `parent` (the Site task) and wires its controls to `controller`.
func build(view: RefCounted, parent: Control, controller: RefCounted) -> void:
	_view = view
	root = VBoxContainer.new()
	root.name = "ParcelPage"
	parent.add_child(root)
	root.add_child(HSeparator.new())
	form_line = _label(root, "")
	_heading("What it is")
	land_use = _label(root, "")
	view.button(root, "Change asset type…", controller.change_type)
	density = view.choice_field(root, "_page_density", "Density")
	density.item_selected.connect(func(index): controller.set_field("density", density.get_item_metadata(index)))
	level = view.number_field(root, "_page_level", "Level (wealth)", 255)
	level.value_changed.connect(func(value): controller.set_field("level", int(value)))
	households = view.number_field(root, "_page_households", "Households", 1000000)
	households.value_changed.connect(func(value): controller.set_field("household_capacity", int(value)))
	profile = view.choice_field(root, "_page_profile", "Economy profile")
	profile.item_selected.connect(func(index): controller.set_field("economy_profile", profile.get_item_metadata(index)))
	workers = _label(root, "")
	front = _label(root, "")
	view.geometry_button(root, "Set front from view", controller.set_front_from_view)
	_heading("Doors")
	door_lines = VBoxContainer.new()
	root.add_child(door_lines)
	var adds := HFlowContainer.new()
	root.add_child(adds)
	add_entrance = view.button(adds, "Add dwelling entrance", controller.add_door.bind("entrance"))
	add_entrance.tooltip_text = "Place a dwelling's own entrance on the model: click on its wall to confirm."
	add_loading_door = view.button(adds, "Add loading door", controller.add_door.bind("loading_door"))
	add_loading_door.tooltip_text = "Place a loading door on the model: click on its wall to confirm."
	door_list = ItemList.new()
	door_list.name = "Doors"
	door_list.custom_minimum_size.y = 96
	door_list.item_selected.connect(controller.select_door)
	root.add_child(door_list)
	door_fields = VBoxContainer.new()
	root.add_child(door_fields)
	door_checks = VBoxContainer.new()
	door_fields.add_child(door_checks)
	var actions := HFlowContainer.new()
	door_fields.add_child(actions)
	mark_main = view.button(actions, "Make main entrance", controller.door_edit.bind("mark_main"))
	to_wall = view.button(actions, "Put on its wall", controller.door_edit.bind("to_wall"))
	to_wall.tooltip_text = "Move the door to the nearest point of the building's outer wall, facing out of it."
	delete_door = view.button(actions, "Delete door", controller.delete_door)
	door_x = _number(door_fields, "_page_door_x", "Position X (m)", -500, 500, TaskPanels.POSITION_STEP_M, controller.set_door.bind("x"))
	door_x.custom_arrow_step = TaskPanels.POSITION_ARROW_STEP_M
	door_z = _number(door_fields, "_page_door_z", "Position Z (m)", -500, 500, TaskPanels.POSITION_STEP_M, controller.set_door.bind("z"))
	door_z.custom_arrow_step = TaskPanels.POSITION_ARROW_STEP_M
	door_facing = _number(door_fields, "_page_door_facing", "Facing out of the wall (°)", -180, 180, 0.1, controller.set_door.bind("facing"))
	door_width = _number(door_fields, "_page_door_width", "Width (m)", 0, 100, 0.1, controller.set_door.bind("width_m"))
	facts_line = _label(root, "")
	facts_button = view.button(root, "Doors from the model's facts", controller.door_edit.bind("from_facts"))
	facts_button.tooltip_text = "Add the doors the model's facts hold that this asset does not state, as a draft writes them. One edit you can undo."
	plot_box = VBoxContainer.new()
	root.add_child(plot_box)
	_heading("Plot on a parcel", plot_box)
	need = _label(plot_box, "")
	plot_refusal = _label(plot_box, "")
	plot_refusal.add_theme_color_override("font_color", BAD_COLOR)
	show_plot = CheckButton.new()
	show_plot.text = "Show the plot on the model"
	show_plot.toggled.connect(func(_on): controller.draw_plot())
	plot_box.add_child(show_plot)
	var picker := HFlowContainer.new()
	plot_box.add_child(picker)
	var group := ButtonGroup.new()
	for index in 5:
		var button := Button.new()
		button.toggle_mode = true
		button.button_group = group
		button.pressed.connect(controller.select_sample.bind(index))
		picker.add_child(button)
		samples.append(button)
	sample_lines = VBoxContainer.new()
	plot_box.add_child(sample_lines)
	drop_box = VBoxContainer.new()
	root.add_child(drop_box)
	_heading("Authored site", drop_box)
	drop_what = _label(drop_box, "")
	drop_after = _label(drop_box, "")
	drop_button = view.button(drop_box, "Drop the authored site", controller.door_edit.bind("drop_site"))

## Fills the page from Rust's `page` for the document `params` and the session's `descriptor`;
## `selected` is the page row of the selected door, or -1.
func fill(page: Dictionary, params: Dictionary, descriptor: Dictionary, session: RefCounted, selected: int) -> void:
	var spawned: bool = page.has("doors")
	root.visible = spawned
	form_line.text = str(page.get("line", ""))
	if not spawned:
		return
	var what: Dictionary = page.get("what", {})
	land_use.text = "Land use: " + str(what.get("land_use", ""))
	front.text = str(what.get("front", ""))
	session._update_choices("density", density, params.get("density"))
	level.value = PreviewGeometry.number(params, "level", 1)
	var residential := str(params.get("zone_type", "")) == "residential"
	_view.rows["_page_households"].visible = residential
	households.value = PreviewGeometry.number(params, "household_capacity", 0)
	_view.rows["_page_profile"].visible = not residential
	session._update_choices("economy_profile", profile, params.get("economy_profile"))
	workers.text = str(descriptor.get("workers", ""))
	workers.visible = not workers.text.is_empty()
	_fill_lines(door_lines, page.get("door_lines", []))
	door_list.clear()
	for door: Dictionary in page.get("doors", []):
		door_list.add_item(str(door["label"]))
		if not door.get("ok", true):
			door_list.set_item_custom_fg_color(door_list.item_count - 1, BAD_COLOR)
	var add: Dictionary = page.get("add", {})
	add_entrance.visible = add.get("entrance", false)
	add_loading_door.visible = add.get("loading_door", false)
	var facts: Dictionary = page.get("facts", {})
	facts_line.text = str(facts.get("line", ""))
	facts_line.visible = not facts_line.text.is_empty()
	facts_button.visible = int(facts.get("count", 0)) > 0
	var preview: Dictionary = page.get("preview", {})
	plot_box.visible = page.has("preview")
	need.text = str(preview.get("need", ""))
	need.visible = not need.text.is_empty()
	plot_refusal.text = str(preview.get("refusal", "")) if preview.get("refusal") != null else ""
	plot_refusal.visible = not plot_refusal.text.is_empty()
	var rows: Array = preview.get("samples", [])
	for index in samples.size():
		samples[index].visible = index < rows.size()
		if index < rows.size():
			samples[index].text = str(rows[index]["label"])
	for child in sample_lines.get_children():
		child.queue_free()
	for row: Dictionary in rows:
		var line := _label(sample_lines, str(row["line"]))
		if not row.get("placed", false):
			line.add_theme_color_override("font_color", BAD_COLOR)
		elif row.has("proof"):
			var proof := _label(sample_lines, "    " + str(row["proof"]))
			if not row.get("proven", false):
				proof.add_theme_color_override("font_color", BAD_COLOR)
	var drop: Dictionary = page.get("drop", {})
	drop_box.visible = page.has("drop")
	drop_what.text = str(drop.get("what", ""))
	drop_after.text = str(drop.get("after", ""))
	select(page, selected)

## Shows the door of page row `row` (-1: none) and its checks.
func select(page: Dictionary, row: int) -> void:
	var doors: Array = page.get("doors", [])
	door_fields.visible = row >= 0 and row < doors.size()
	if not door_fields.visible:
		door_list.deselect_all()
		return
	door_list.select(row)
	var door: Dictionary = doors[row]
	_fill_lines(door_checks, door.get("lines", []).map(func(text): return {"text": text, "ok": door.get("ok", true)}))
	mark_main.visible = door.get("can_mark_main", false)
	for control: Control in [to_wall, delete_door, door_x, door_z, door_facing]:
		control.visible = door.get("editable", false)
	for key in ["_page_door_x", "_page_door_z", "_page_door_facing"]:
		_view.rows[key].visible = door.get("editable", false)
	_view.rows["_page_door_width"].visible = door.get("width", false)

## Sets the selected door's fields without sending edits.
func show_door(position: Vector3, facing: float, width: float) -> void:
	for spin: SpinBox in [door_x, door_z, door_facing, door_width]:
		spin.set_block_signals(true)
	door_x.value = position.x
	door_z.value = position.z
	door_facing.value = facing
	door_width.value = width
	for spin: SpinBox in [door_x, door_z, door_facing, door_width]:
		spin.set_block_signals(false)

## Marks sample `index` as the one drawn.
func select_sample(index: int) -> void:
	if index < samples.size():
		samples[index].set_pressed_no_signal(true)

func _fill_lines(box: VBoxContainer, lines: Array) -> void:
	for child in box.get_children():
		box.remove_child(child)
		child.queue_free()
	for line: Dictionary in lines:
		var label := _label(box, str(line.get("text", "")))
		if not line.get("ok", true):
			label.add_theme_color_override("font_color", BAD_COLOR)

func _heading(text: String, parent: Control = root) -> void:
	parent.add_child(HSeparator.new())
	var label := _label(parent, text)
	label.add_theme_font_size_override("font_size", 13)

func _label(parent: Control, text: String) -> Label:
	var label := Label.new()
	label.text = text
	label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	parent.add_child(label)
	return label

func _number(parent: Control, key: String, title: String, minimum: float, maximum: float, step: float, callback: Callable) -> SpinBox:
	var spin: SpinBox = _view.number_field(parent, key, title, maximum, step)
	spin.min_value = minimum
	spin.allow_lesser = true
	spin.value_changed.connect(callback)
	return spin
