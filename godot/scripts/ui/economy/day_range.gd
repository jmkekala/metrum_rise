# SPDX-License-Identifier: GPL-3.0-or-later

## The economy window's switch between yesterday, 7 and 30 days, and the key of a chart's colours.
extends HBoxContainer

const Controls := preload("res://scripts/ui/road_card_controls.gd")
const Card := preload("res://scripts/ui/building_card.gd")
const Sheet := preload("res://scripts/ui/economy/sheet.gd")
const DAYS: Array[int] = [1, 7, 30]

signal chosen(days: int)

var _controls := Controls.new()
var _buttons: Array[Button] = []


func _init() -> void:
	add_theme_constant_override("separation", 0)
	size_flags_horizontal = Control.SIZE_EXPAND | Control.SIZE_SHRINK_END
	size_flags_vertical = Control.SIZE_SHRINK_CENTER
	for i in DAYS.size():
		var part := _controls.button(["Yesterday", "7 days", "30 days"][i], 16)
		part.set_meta("segment", i)
		part.toggle_mode = true
		part.custom_minimum_size = Vector2(Sheet.px([88.0, 72.0, 80.0][i]), Sheet.px(34.0))
		part.pressed.connect(func() -> void: chosen.emit(DAYS[i]))
		add_child(part)
		_buttons.append(part)


func show_days(days: int) -> void:
	for i in DAYS.size():
		_buttons[i].set_pressed_no_signal(DAYS[i] == days)


func set_night(night: bool) -> void:
	_controls.set_look(Card.look_for("utility", night))


## Names the colours of a chart: each `[colour, name]`.
static func key(parent: Control, named: Array) -> void:
	var line := Sheet.across(18.0)
	for one: Array in named:
		line.add_child(swatch(one[0], one[1]))
	parent.add_child(line)


static func swatch(colour: String, name: String, kind := "SubValue") -> Control:
	var both := Sheet.across(7.0)
	var square := preload("res://scripts/ui/economy/meter.gd").new(11.0, false)
	square.custom_minimum_size.x = Sheet.px(11.0)
	square.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	square.parts = [[1.0, colour]] as Array[Array]
	both.add_child(square)
	both.add_child(Sheet.label(name, kind))
	return both
