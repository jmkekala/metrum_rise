# SPDX-License-Identifier: GPL-3.0-or-later

## Drive mode's gauge (docs/vehicles.md "Drive mode"): the revs as a rising arc of notches with the
## red line at its end, and inside it the speed and the gear.
extends Control

const UIStyle := preload("res://scripts/ui/ui_style.gd")

const SIZE_PX := Vector2(330.0, 250.0)
# The arc's middle and radius; it runs from the bottom, up the right side.
const MIDDLE := Vector2(120.0, 78.0)
const RADIUS := 142.0
const WIDTH := 17.0
const FROM_DEG := 78.0
const TO_DEG := -22.0
const NOTCHES := 50
const RED_SHARE := 0.88
const UNLIT := Color(1.0, 1.0, 1.0, 0.16)
const SHADE := Color(0.0, 0.0, 0.0, 0.55)

var _kmh := 0
var _gear := 1
var _lit := 0
# The revs at the arc's end, and those between two numbers beside it.
var _full := 8000.0
var _step := 2000.0
var _red := 7200.0


func _init() -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE


## Fits the scale to an engine.
func fit(red_line: float) -> void:
	_red = red_line
	_step = 2000.0 if red_line > 4000.0 else 500.0
	_full = ceilf(red_line / _step * 1.05) * _step
	queue_redraw()


func show_state(kmh: int, gear: int, rpm: float) -> void:
	var lit := roundi(clampf(rpm / _full, 0.0, 1.0) * NOTCHES)
	if kmh == _kmh and gear == _gear and lit == _lit:
		return
	_kmh = kmh
	_gear = gear
	_lit = lit
	queue_redraw()


func _draw() -> void:
	var unit := UIStyle.scaled_px(1.0)
	custom_minimum_size = SIZE_PX * unit
	draw_set_transform(size - SIZE_PX * unit, 0.0, Vector2.ONE * unit)
	var red_from := _red * RED_SHARE / _full
	for i in NOTCHES:
		var share := (i + 0.5) / NOTCHES
		var out := Vector2.from_angle(deg_to_rad(lerpf(FROM_DEG, TO_DEG, share)))
		# The arc grows thicker with the revs.
		var width := WIDTH * lerpf(0.55, 1.0, share)
		var colour := UIStyle.SIGN_RED if share > red_from else UIStyle.HUD_ACCENT
		if i >= _lit:
			colour = Color(colour, 0.35) if share > red_from else UNLIT
		var from := MIDDLE + out * (RADIUS - width)
		var to := MIDDLE + out * RADIUS
		draw_line(from + Vector2.ONE, to + Vector2.ONE, SHADE, 4.6, true)
		draw_line(from, to, colour, 3.4, true)
	var font := get_theme_default_font()
	var number := 0.0
	while number <= _full + 1.0:
		var at := MIDDLE + Vector2.from_angle(deg_to_rad(lerpf(FROM_DEG, TO_DEG, number / _full))) * (RADIUS + 19.0)
		var text := str(roundi(number / 1000.0)) if _step >= 1000.0 else "%.1f" % (number / 1000.0)
		if number > 0.0:
			_text(font, at + Vector2(0.0, 6.0), text, 17, UIStyle.SIGN_RED if number / _full > red_from else UIStyle.TEXT_PRIMARY, 0.5)
		number += _step
	var right := MIDDLE.x + 88.0
	_text(font, Vector2(right, MIDDLE.y + 62.0), str(_kmh), 64, UIStyle.TEXT_PRIMARY, 1.0)
	_text(font, Vector2(right, MIDDLE.y + 86.0), "km/h", 18, UIStyle.TEXT_DIM, 1.0)
	_text(font, Vector2(right, MIDDLE.y + 4.0), "R" if _gear == 0 else str(_gear), 34, UIStyle.HUD_ACCENT, 1.0)


# `text` on the baseline `at`, that share of its width to the left of it, over a soft shadow.
func _text(font: Font, at: Vector2, text: String, font_size: int, colour: Color, share: float) -> void:
	at.x -= font.get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size).x * share
	draw_string_outline(font, at, text, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size, 5, SHADE)
	draw_string(font, at, text, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size, colour)
