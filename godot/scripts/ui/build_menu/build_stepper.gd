# SPDX-License-Identifier: GPL-3.0-or-later

## A number between a minus and a plus. Holding either keeps stepping.
extends HBoxContainer

const Look = preload("res://scripts/ui/build_menu/build_look.gd")
const Option = preload("res://scripts/ui/build_menu/build_option.gd")
const HOLD_S := 0.4
const REPEAT_S := 0.07

signal value_changed(value: float)

var min_value := 1.0
var max_value := 100.0
var step := 1.0
var unit := "m"
## A faded stepper that does nothing.
var editable := true:
	set(on):
		editable = on
		modulate.a = 1.0 if on else 0.45
		_less.disabled = not on
		_more.disabled = not on
var value := 1.0:
	set(to):
		value = clampf(to, min_value, max_value)
		_figure.text = "%s %s" % [String.num(value, 1).trim_suffix(".0"), unit]

var _less := Option.make("−")
var _more := Option.make("+")
var _figure := Label.new()
var _timer := Timer.new()
var _direction := 0

func _init() -> void:
	add_theme_constant_override("separation", 0)
	_figure.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	for part: Control in [_less, _figure, _more]:
		add_child(part)
	add_child(_timer)
	_timer.timeout.connect(_repeat)
	_less.button_down.connect(_hold.bind(-1))
	_more.button_down.connect(_hold.bind(1))
	_less.button_up.connect(_timer.stop)
	_more.button_up.connect(_timer.stop)

func _notification(what: int) -> void:
	if what == NOTIFICATION_THEME_CHANGED:
		_figure.custom_minimum_size.x = Look.text_width("100 m", 14)

func _hold(direction: int) -> void:
	_direction = direction
	_step()
	_timer.start(HOLD_S)

func _repeat() -> void:
	_step()
	_timer.start(REPEAT_S)

func _step() -> void:
	var before := value
	value += step * _direction
	if value != before:
		value_changed.emit(value)
