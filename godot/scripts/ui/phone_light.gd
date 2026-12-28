# SPDX-License-Identifier: GPL-3.0-or-later

## The notification light on the menu bar's phone button (docs/ui.md "The city's phone"): it glows and
## fades slowly while the phone, put down again, holds news nobody has looked at.
extends Control

const UIStyle := preload("res://scripts/ui/ui_style.gd")

## One glow and the dark after it, in seconds, and the glow's share of that.
const CYCLE_S := 2.8
const GLOW := 0.6
const RADIUS := 3.0

## Whether there is such news.
var is_on := func() -> bool: return false

var _lit_s := 0.0


func _init() -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	set_anchors_preset(Control.PRESET_FULL_RECT)


func _process(delta: float) -> void:
	var was_dark := _lit_s == 0.0
	_lit_s = _lit_s + delta if is_on.call() else 0.0
	if _lit_s > 0.0 or not was_dark:
		queue_redraw()


## How bright it is `at` seconds after it came on, 0 to 1.
static func glow(at: float) -> float:
	var share := fmod(at, CYCLE_S) / (CYCLE_S * GLOW)
	return pow(sin(share * PI), 2.0) if share < 1.0 else 0.0


func _draw() -> void:
	var light := glow(_lit_s)
	if light <= 0.0:
		return
	# On the phone's upper right corner.
	var at := size * Vector2(0.74, 0.22)
	var radius := RADIUS * UIStyle.ui_scale()
	draw_circle(at, radius * 2.0, Color(UIStyle.HUD_ACCENT, 0.22 * light), true, -1.0, true)
	draw_circle(at, radius, Color(UIStyle.HUD_ACCENT.lightened(0.2), light), true, -1.0, true)
