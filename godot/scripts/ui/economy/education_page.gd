# SPDX-License-Identifier: GPL-3.0-or-later

## The economy window's Education: school and university places against those who use them, and the
## adults, those without a job and the open jobs by schooling (`get_education_overview`).
extends VBoxContainer

const Sheet := preload("res://scripts/ui/economy/sheet.gd")
const Meter := preload("res://scripts/ui/economy/meter.gd")
const UIStyle := preload("res://scripts/ui/ui_style.gd")
const LEVELS := ["None", "Secondary", "University"]
const COLUMNS := [["adults", "Adults"], ["jobless", "Without a job"], ["open_jobs", "Open jobs"]]

var _places: Array[Label] = []
var _bars: Array[Meter] = []
var _school_age: Label
var _refused: Label
var _warning := Sheet.label("", "WarnValue")
var _warning_band: Control
# By column's field: the levels' labels, then the sum's.
var _cells: Dictionary[String, Array] = {}


func _init() -> void:
	add_theme_constant_override("separation", 0)
	var sides := Sheet.columns(self, false)
	for i in 2:
		_places.append(Sheet.heading(sides[i], ["Schools", "Universities"][i]))
		_bars.append(Meter.new())
		Sheet.band(sides[i], "Plain", _bars[i])
		var gap := Control.new()
		gap.custom_minimum_size.y = Sheet.px(9.0)
		sides[i].add_child(gap)
	_school_age = Sheet.row(sides[0], "Children aged 7 to 17")
	_refused = Sheet.row(sides[1], "Turned away yesterday")
	_warning_band = Sheet.band(sides[0], "Warn", _warning)
	var work := Sheet.down()
	Sheet.band(self, "Block", work)
	Sheet.heading(work, "Work")
	var titles := COLUMNS.map(func(column: Array) -> String: return column[1])
	_add_line(work, "Schooling", "Key", "Key", titles)
	for column: Array in COLUMNS:
		_cells[column[0]] = []
	for level: String in LEVELS:
		_add_line(work, level, "Key", "Value")
	_add_line(work, "All", "Total", "Total")


# A line of the table; without `titles` its cells are kept.
func _add_line(table: Control, title: String, key: String, value: String, titles := []) -> void:
	var line := Sheet.across()
	table.add_child(line)
	for i in COLUMNS.size() + 1:
		var text := Sheet.label(title if i == 0 else ("" if titles.is_empty() else titles[i - 1]), key if i == 0 else value)
		if i > 0:
			text.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
			if titles.is_empty():
				_cells[COLUMNS[i - 1][0]].append(text)
		var cell := Sheet.band(line, "Row", text)
		cell.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		cell.custom_minimum_size.x = Sheet.px(200.0)


## Shows `education`, and the band when `without_place` children lack a school place
## (`get_schooling_warnings`).
func fill(education: Dictionary, without_place: int) -> void:
	var count := func(key: String) -> int: return int(education.get(key, 0))
	for i in 2:
		var used: int = count.call(["pupils", "students"][i])
		var places: int = count.call(["school_places", "university_places"][i])
		_places[i].text = "%s of %s places" % [UIStyle.thousands(used), UIStyle.thousands(places)]
		_bars[i].parts = [[float(used) / maxi(places, 1), "text"]] as Array[Array]
	_school_age.text = UIStyle.thousands(count.call("school_age"))
	_refused.text = UIStyle.thousands(count.call("university_refused"))
	_warning_band.visible = without_place > 0
	_warning.text = "1 child has no school place" if without_place == 1 else "%s children have no school place" % UIStyle.thousands(without_place)
	for column: Array in COLUMNS:
		var counts: PackedInt64Array = education.get(column[0], PackedInt64Array([0, 0, 0]))
		var all := 0
		for level in LEVELS.size():
			_cells[column[0]][level].text = UIStyle.thousands(counts[level])
			all += counts[level]
		_cells[column[0]][-1].text = UIStyle.thousands(all)
	# Jobs that nobody without a job has the schooling for.
	var unfillable: PackedInt64Array = education.get("unfillable_jobs", PackedInt64Array([0, 0, 0]))
	for level in LEVELS.size():
		var cell: Label = _cells["open_jobs"][level]
		cell.theme_type_variation = "WarnValue" if unfillable[level] > 0 else "Value"
		cell.get_parent().theme_type_variation = "WarnRow" if unfillable[level] > 0 else "Row"
