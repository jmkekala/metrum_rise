# SPDX-License-Identifier: GPL-3.0-or-later

## A thin bar of the economy window: parts of the whole width, each in a colour of its theme.
extends Control

const Sheet := preload("res://scripts/ui/economy/sheet.gd")

## Each part's share of the width and its colour's name.
var parts: Array[Array] = []:
	set(value):
		if value != parts:
			parts = value
			queue_redraw()
## Whether what the parts leave over is drawn faintly.
var has_track := true


func _init(height := 3.0, track := true) -> void:
	has_track = track
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	custom_minimum_size.y = Sheet.px(height)


func _draw() -> void:
	if has_track:
		draw_rect(Rect2(Vector2.ZERO, size), get_theme_color("faint", Sheet.COLOURS))
	var gap := float(Sheet.px(2.0)) if parts.size() > 1 else 0.0
	var x := 0.0
	for part in parts:
		var wide: float = size.x * clampf(part[0], 0.0, 1.0)
		if wide > 0.0:
			draw_rect(Rect2(x, 0.0, maxf(wide - gap, 1.0), size.y), get_theme_color(part[1], Sheet.COLOURS))
		x += wide
