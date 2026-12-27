# SPDX-License-Identifier: GPL-3.0-or-later

## A phone that comes up from the bottom left: its case, how it rises and peeks, and the text and
## panels on it. `job_phone.gd` is drive mode's and `city_phone.gd` the city view's.
extends Control

const UIStyle := preload("res://scripts/ui/ui_style.gd")

const PHONE := Vector2(330.0, 560.0)
const FROM_CORNER := Vector2(30.0, 26.0)
const BEZEL := 9.0
const LIST_TOP := 88.0
const ROW := 82.0
# How much of the phone shows while it only tells of something new.
const PEEK := LIST_TOP + ROW - 12.0
const PEEK_S := 4.5
const RISE_RATE := 7.0
const BODY := Color(0.03, 0.03, 0.04, 1.0)
const SCREEN := Color(0.10, 0.11, 0.13, 1.0)
const LIT := Color(1.0, 1.0, 1.0, 0.10)

var is_open := false

var _peek_s := 0.0
# How far it comes up for that.
var _peek_up := PEEK
# How much of the phone is up, in its own units.
var _up := 0.0
# How far it leans about its lower edge, in radians.
var _lean := 0.0


func _init() -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	set_process(false)


## Whether `at`, on the screen, is on the open phone.
func covers(at: Vector2) -> bool:
	return is_open and Rect2(_corner(), PHONE * UIStyle.ui_scale()).has_point(at)


# The edge it rises from.
func _floor_y() -> float:
	return size.y


func _corner() -> Vector2:
	var unit := UIStyle.ui_scale()
	return Vector2(FROM_CORNER.x * unit, _floor_y() - (_up + FROM_CORNER.y * _up / PHONE.y) * unit)


func _process(delta: float) -> void:
	_peek_s -= delta
	var goal := PHONE.y if is_open else (_peek_up if _peek_s > 0.0 else 0.0)
	_up = lerpf(_up, goal, 1.0 - exp(-RISE_RATE * delta))
	if absf(_up - goal) < 0.5:
		_up = goal
		if goal == 0.0 or is_open:
			set_process(false)
	queue_redraw()


# The empty phone with `title` on its screen; everything after it is drawn in the phone's own units.
func _draw_case(title: String) -> void:
	var unit := UIStyle.ui_scale()
	var foot := Vector2(PHONE.x * 0.5, PHONE.y) * unit
	draw_set_transform(_corner() + foot - foot.rotated(_lean), _lean, Vector2.ONE * unit)
	_panel(Rect2(Vector2.ZERO, PHONE), BODY, 40)
	_panel(Rect2(Vector2.ONE * BEZEL, PHONE - Vector2.ONE * BEZEL * 2.0), SCREEN, 32)
	# The camera.
	_panel(Rect2(PHONE.x * 0.5 - 34.0, BEZEL + 9.0, 68.0, 18.0), BODY, 9)
	_text(Vector2(BEZEL + 20.0, 72.0), title, 26, UIStyle.TEXT_PRIMARY)


func _badge(row: Rect2, tint: Color, icon: Texture2D) -> void:
	var at := Vector2(row.position.x + 34.0, row.get_center().y)
	draw_circle(at, 23.0, tint, true, -1.0, true)
	draw_texture_rect(icon, Rect2(at - Vector2.ONE * 14.0, Vector2.ONE * 28.0), false)


func _width(text: String, letters: int) -> float:
	return get_theme_default_font().get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1, letters).x


# Text cut with an ellipsis where it would not fit `room`.
func _text(at: Vector2, text: String, letters: int, colour: Color, room := -1.0) -> void:
	if room > 0.0 and _width(text, letters) > room:
		while text.length() > 1 and _width(text + "…", letters) > room:
			text = text.left(-1)
		text = text.strip_edges() + "…"
	draw_string(get_theme_default_font(), at, text, HORIZONTAL_ALIGNMENT_LEFT, -1, letters, colour)


func _panel(box: Rect2, colour: Color, corner: int) -> void:
	var panel := StyleBoxFlat.new()
	panel.bg_color = colour
	panel.set_corner_radius_all(corner)
	draw_style_box(panel, box)
