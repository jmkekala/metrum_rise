# SPDX-License-Identifier: GPL-3.0-or-later

## A small control of the build menu's strip: a word, with an icon before it or a tick box. A
## `boxed` one is a switch (its `button_pressed` is the state); any other is one of a row, dark
## while `chosen`.
extends "res://scripts/ui/build_menu/build_button.gd"

const HEIGHT := 28.0
const TEXT := 14.0

var icon_texture: Texture2D
var boxed := false
## Without a word the icon alone, in a square of this side.
var side := 0.0

static func make(title: String, picture: Texture2D = null) -> Button:
	var made: Button = new()
	made.text = title
	made.icon_texture = picture
	made.remeasure()
	return made

static func switch(title: String) -> Button:
	var made: Button = new()
	made.text = title
	made.boxed = true
	made.toggle_mode = true
	made.remeasure()
	return made

func measured() -> Vector2:
	if side > 0.0:
		return Vector2.ONE * Look.px(side)
	var width := Look.text_width(text, TEXT) + 2.0 * Look.px(5 if boxed else 7)
	if icon_texture != null or boxed:
		width += Look.px(15 if boxed else 18) + Look.px(5)
	return Vector2(width, Look.px(HEIGHT))

func _draw() -> void:
	var rect := Rect2(Vector2.ZERO, size)
	if chosen:
		draw_rect(rect, Look.color("chosen"))
	elif is_hovered() and not disabled:
		draw_rect(rect, Look.color("hover"))
	var ink := Look.color("chosen_ink" if chosen else "ink")
	if disabled:
		ink.a = 0.4
	if side > 0.0:
		Look.draw_contained(self, icon_texture, rect.grow(-size.x * 0.3), ink)
		return
	var x := Look.px(5 if boxed else 7)
	if boxed:
		var box := Rect2(x, roundf((size.y - Look.px(15)) * 0.5), Look.px(15), Look.px(15))
		if button_pressed:
			draw_rect(box, ink)
			var tick := PackedVector2Array([Vector2(0.2, 0.52), Vector2(0.42, 0.74), Vector2(0.82, 0.26)])
			for i in tick.size():
				tick[i] = box.position + tick[i] * box.size.x
			draw_polyline(tick, Look.color("sheet"), Look.px(2), true)
		else:
			draw_rect(box.grow(-Look.px(1) * 0.5), ink, false, Look.px(1.5))
		x = box.end.x + Look.px(5)
	elif icon_texture != null:
		var room := Look.px(18)
		Look.draw_contained(self, icon_texture, Rect2(x, (size.y - room) * 0.5, room, room), ink)
		x += room + Look.px(5)
	Look.draw_line_of(self, text, Rect2(x, 0, size.x - x, size.y), TEXT, ink)
