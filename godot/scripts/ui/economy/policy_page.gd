# SPDX-License-Identifier: GPL-3.0-or-later

## The economy window's Policy: the taxes, benefits and fees with their sliders and what each brought in or
## cost yesterday, and the chosen one's history. Ranges, steps and values are the game's
## (`fiscal_policy_controls`).
extends VBoxContainer

const Sheet := preload("res://scripts/ui/economy/sheet.gd")
const DayChart := preload("res://scripts/ui/economy/day_chart.gd")
const DayRange := preload("res://scripts/ui/economy/day_range.gd")
const MARKS := "res://assets/ui/icons/marks/"
const TAXES := "Taxes"
# Names by policy; the mark and its colour for a tax on one kind of land.
const NAMES := {
	"unemployment_max_days": "Paid for at most",
	"residential_property_tax_per_home_per_day": "Property tax, homes",
	"commercial_property_tax_per_building_per_day": "Property tax, shops",
	"industrial_property_tax_per_building_per_day": "Property tax, industry",
	"property_tax_level_multiplier": "Extra per building level",
}
const LAND := {
	"residential_property_tax_per_home_per_day": ["place_home", "housing"],
	"commercial_property_tax_per_building_per_day": ["place_shop", "commercial"],
	"industrial_property_tax_per_building_per_day": ["place_work", "industrial"],
}
# Their field is all of the benefit's or the tax's, so the row shows no sum; its chart has that name.
const WHOLE := {"unemployment_max_days": "Unemployment benefit", "property_tax_level_multiplier": "Property tax"}

signal value_chosen(policy: String, value: float)

var day_range := DayRange.new()

var _chosen := ""
# By policy: its band, name, mark, slider, value and yesterday's sum.
var _rows: Dictionary[String, Dictionary] = {}
var _controls: Dictionary[String, Dictionary] = {}
var _sides: Array[VBoxContainer]
var _title: Array[Label]
var _chart := DayChart.new(128.0)
var _chart_band: Control
var _entries: Array = []


func _init() -> void:
	add_theme_constant_override("separation", 0)
	_sides = Sheet.columns(self, false)
	for i in 2:
		Sheet.heading(_sides[i], ["Taxes", "Benefits and fees"][i], "Cap").text = "Yesterday"
	var head := Sheet.across(36.0)
	Sheet.band(self, "Row", head)
	_title = Sheet.figure(head, "Stat")
	head.add_child(day_range)
	_chart_band = Sheet.band(self, "Plain", _chart)
	_chart.mouse_filter = Control.MOUSE_FILTER_PASS


func _notification(what: int) -> void:
	if what == NOTIFICATION_THEME_CHANGED:
		for policy in _rows:
			_dress(policy)


func _add_row(control: Dictionary) -> void:
	var policy: String = control["id"]
	var line := Sheet.across(10.0)
	line.custom_minimum_size.y = Sheet.px(37.0)
	var names := Sheet.across(8.0)
	names.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	line.add_child(names)
	var name := Sheet.label(NAMES.get(policy, control["label"]), "Key")
	names.add_child(name)
	var mark: TextureRect = null
	if LAND.has(policy):
		mark = TextureRect.new()
		mark.texture = load(MARKS + LAND[policy][0] + ".svg")
		mark.texture_filter = CanvasItem.TEXTURE_FILTER_LINEAR_WITH_MIPMAPS
		mark.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
		mark.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
		mark.custom_minimum_size = Vector2.ONE * Sheet.px(18.0)
		mark.mouse_filter = Control.MOUSE_FILTER_IGNORE
		names.add_child(mark)
	var slider := Sheet.slider(control["min"], control["max"], control["step"])
	slider.custom_minimum_size.x = Sheet.px(92.0)
	slider.drag_started.connect(_choose.bind(policy))
	slider.value_changed.connect(_on_slider.bind(policy))
	line.add_child(slider)
	var value := Sheet.label("", "Value")
	var sum := Sheet.label("", "Key")
	for one: Array in [[value, 62.0], [sum, 78.0]]:
		one[0].custom_minimum_size.x = Sheet.px(one[1])
		one[0].horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
		line.add_child(one[0])
	var band := Sheet.band(_sides[0 if control.get("group", "") == TAXES else 1], "Policy", line)
	band.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	band.gui_input.connect(func(event: InputEvent) -> void:
		if event is InputEventMouseButton and event.pressed and event.button_index == MOUSE_BUTTON_LEFT:
			_choose(policy))
	_rows[policy] = {"band": band, "name": name, "mark": mark, "slider": slider, "value": value, "sum": sum, "hover": false}
	band.mouse_entered.connect(_point_at.bind(policy, true))
	band.mouse_exited.connect(_point_at.bind(policy, false))


func _point_at(policy: String, on: bool) -> void:
	_rows[policy]["hover"] = on
	_dress(policy)


# The chosen row is the menu's chosen button.
func _dress(policy: String) -> void:
	var row := _rows[policy]
	var is_chosen := policy == _chosen
	row["band"].theme_type_variation = "PolicyChosen" if is_chosen else ("PolicyHover" if row["hover"] else "Policy")
	row["name"].theme_type_variation = "ChosenKey" if is_chosen else "Key"
	row["value"].theme_type_variation = "ChosenValue" if is_chosen else "Value"
	row["sum"].theme_type_variation = "ChosenKey" if is_chosen else "SubValue"
	row["slider"].theme_type_variation = "ChosenSlider" if is_chosen else ""
	if row["mark"] != null:
		row["mark"].modulate = get_theme_color("chosen_ink" if is_chosen else LAND[policy][1], Sheet.COLOURS)


func _choose(policy: String) -> void:
	if policy == _chosen:
		return
	var before := _chosen
	_chosen = policy
	if _rows.has(before):
		_dress(before)
	_dress(policy)
	_show_history()


func _on_slider(value: float, policy: String) -> void:
	_choose(policy)
	_rows[policy]["value"].text = value_text(value, _controls[policy]["unit"])
	value_chosen.emit(policy, value)


static func value_text(value: float, unit: String) -> String:
	match unit:
		"percent": return "%d%%" % roundi(value * 100.0)
		"days": return "%d day%s" % [roundi(value), "" if roundi(value) == 1 else "s"]
		"days_or_closed": return "Closed" if roundi(value) == 0 else value_text(value, "days")
		"currency_or_free": return "Free" if roundi(value) == 0 else Sheet.money(value)
		"multiplier": return "×%.2f" % value
		_: return Sheet.money(value)


## Shows the policies of `overview` and the closed days `entries`.
func fill(overview: Dictionary, entries: Array) -> void:
	_entries = entries
	for control: Dictionary in overview.get("fiscal_policy_controls", []):
		var policy: String = control["id"]
		_controls[policy] = control
		if not _rows.has(policy):
			_add_row(control)
			if _chosen.is_empty() and control.get("group", "") == TAXES:
				_chosen = policy
			_dress(policy)
		var row := _rows[policy]
		Sheet.follow(row["slider"], control["value"])
		row["value"].text = value_text(row["slider"].value, control["unit"])
		if not WHOLE.has(policy):
			var sum := 0.0 if entries.is_empty() else float(entries[-1].get(control["impact_field"], 0.0))
			row["sum"].text = Sheet.signed_money(-sum if control["impact_kind"] == "expense" else sum)
	_show_history()


func _show_history() -> void:
	if not _controls.has(_chosen):
		return
	var control := _controls[_chosen]
	var field: String = control["impact_field"]
	var name: String = WHOLE.get(_chosen, NAMES.get(_chosen, control["label"]))
	_title[0].text = name
	_title[1].text = Sheet.money(Sheet.sum(_entries, field)) + (" paid" if control["impact_kind"] == "expense" else " collected")
	_chart_band.visible = _entries.size() > 1
	var entries := _entries
	_chart.show_line(Sheet.days_of(entries), Sheet.series(entries, field), Sheet.short_money,
		func(day: int) -> Array: return [[name, Sheet.money(entries[day][field])]])
