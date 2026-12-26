# SPDX-License-Identifier: GPL-3.0-or-later

## Drive mode's phone (docs/vehicles.md "Jobs"): it comes up at the bottom left with the jobs on
## offer and the switch that turns them off. DriveMode owns the keys and calls `step` and `press`;
## rows take clicks.
extends Control

const UIStyle := preload("res://scripts/ui/ui_style.gd")
const Coin := preload("res://assets/ui/icons/money.svg")
const ICONS := {
	"taxi": preload("res://assets/ui/icons/agents.svg"),
	"food": preload("res://assets/ui/icons/commercial.svg"),
	"goods": preload("res://assets/ui/icons/industry.svg"),
	"patient": preload("res://assets/ui/icons/healthcare.svg"),
	"yard": preload("res://assets/ui/icons/brush.svg"),
	"hearse": preload("res://assets/ui/icons/agents.svg"),
}
const TINTS := {
	"taxi": Color(0.93, 0.70, 0.13),
	"food": Color(0.85, 0.35, 0.28),
	"goods": Color(0.27, 0.52, 0.80),
	"patient": Color(0.80, 0.18, 0.16),
	"yard": Color(0.24, 0.58, 0.36),
	"hearse": Color(0.36, 0.38, 0.42),
}

signal accepted(offer: Dictionary)
signal switched(on: bool)

const PHONE := Vector2(330.0, 560.0)
const FROM_CORNER := Vector2(30.0, 26.0)
const BEZEL := 9.0
const LIST_TOP := 88.0
const ROW := 82.0
const SWITCH_ROW := 62.0
# How much of the phone shows while it only tells of a new job.
const PEEK := LIST_TOP + ROW - 12.0
const PEEK_S := 4.5
const RISE_RATE := 7.0
const BODY := Color(0.03, 0.03, 0.04, 1.0)
const SCREEN := Color(0.10, 0.11, 0.13, 1.0)
const LIT := Color(1.0, 1.0, 1.0, 0.10)

var is_open := false
var is_on := true
var offers: Array[Dictionary] = []
## What the switch turns on and off, and what an empty list says.
var work := "Taxi and deliveries"
var when_empty := "Nothing nearby right now"

var _at := 0
var _peek_s := 0.0
# How much of the phone is up, in its own units.
var _up := 0.0


func _init() -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	set_process(false)


func open() -> void:
	is_open = true
	_at = 0 if is_on and not offers.is_empty() else offers.size()
	mouse_filter = Control.MOUSE_FILTER_PASS
	set_process(true)


func close() -> void:
	is_open = false
	_peek_s = 0.0
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	set_process(true)


## Shows the first offer for a moment.
func peek() -> void:
	if not is_open and not offers.is_empty():
		_peek_s = PEEK_S
		set_process(true)


func show_offers(list: Array[Dictionary]) -> void:
	var on_switch := _at >= offers.size() and not offers.is_empty()
	offers = list
	_at = offers.size() if on_switch else mini(_at, offers.size())
	queue_redraw()


## Moves the choice; the switch comes after the last offer.
func step(by: int) -> void:
	_at = posmod(_at + by, _rows() + 1)
	queue_redraw()


## Takes the chosen offer, or flips the switch.
func press() -> void:
	if _at < _rows():
		accepted.emit(offers[_at])
		close()
		return
	is_on = not is_on
	_at = _rows()
	switched.emit(is_on)
	queue_redraw()


## Whether `at`, on the screen, is on the open phone.
func covers(at: Vector2) -> bool:
	return is_open and Rect2(_corner(), PHONE * UIStyle.ui_scale()).has_point(at)


func _rows() -> int:
	return offers.size() if is_on else 0


func _corner() -> Vector2:
	var unit := UIStyle.ui_scale()
	return Vector2(FROM_CORNER.x * unit, size.y - (_up + FROM_CORNER.y * _up / PHONE.y) * unit)


func _process(delta: float) -> void:
	_peek_s -= delta
	var goal := PHONE.y if is_open else (PEEK if _peek_s > 0.0 else 0.0)
	_up = lerpf(_up, goal, 1.0 - exp(-RISE_RATE * delta))
	if absf(_up - goal) < 0.5:
		_up = goal
		if goal == 0.0 or is_open:
			set_process(false)
	queue_redraw()


func _gui_input(event: InputEvent) -> void:
	if not (event is InputEventMouseButton or event is InputEventMouseMotion) or not covers(event.position):
		return
	var at: Vector2 = (event.position - _corner()) / UIStyle.ui_scale()
	for i in _rows() + 1:
		if _row_box(i).has_point(at):
			if i != _at:
				_at = i
				queue_redraw()
			if event is InputEventMouseButton and event.pressed and event.button_index == MOUSE_BUTTON_LEFT:
				press()
			accept_event()
			return


func _row_box(i: int) -> Rect2:
	var wide := PHONE.x - BEZEL * 2.0 - 16.0
	if i >= _rows():
		return Rect2(BEZEL + 8.0, PHONE.y - BEZEL - SWITCH_ROW - 14.0, wide, SWITCH_ROW)
	return Rect2(BEZEL + 8.0, LIST_TOP + ROW * i, wide, ROW - 6.0)


func _draw() -> void:
	if _up <= 0.0:
		return
	draw_set_transform(_corner(), 0.0, Vector2.ONE * UIStyle.ui_scale())
	_panel(Rect2(Vector2.ZERO, PHONE), BODY, 40)
	_panel(Rect2(Vector2.ONE * BEZEL, PHONE - Vector2.ONE * BEZEL * 2.0), SCREEN, 32)
	# The camera.
	_panel(Rect2(PHONE.x * 0.5 - 34.0, BEZEL + 9.0, 68.0, 18.0), BODY, 9)
	_text(Vector2(BEZEL + 20.0, 72.0), "Jobs", 26, UIStyle.TEXT_PRIMARY)
	if is_open:
		_panel(_row_box(_at), LIT, 16)
	for i in _rows():
		_offer(_row_box(i), offers[i])
	if is_on and offers.is_empty():
		_text(Vector2(BEZEL + 20.0, LIST_TOP + 34.0), when_empty, 18, UIStyle.TEXT_DIM)
	var row := _row_box(_rows())
	_text(Vector2(row.position.x + 12.0, row.get_center().y + 7.0), work, 19, UIStyle.TEXT_PRIMARY)
	var knob := Rect2(row.end.x - 64.0, row.get_center().y - 15.0, 52.0, 30.0)
	_panel(knob, UIStyle.HUD_ACCENT if is_on else Color(1.0, 1.0, 1.0, 0.22), 15)
	draw_circle(Vector2(knob.end.x - 15.0 if is_on else knob.position.x + 15.0, knob.get_center().y), 11.5, Color.WHITE, true, -1.0, true)


func _offer(row: Rect2, offer: Dictionary) -> void:
	var middle := row.get_center().y
	var badge := Vector2(row.position.x + 34.0, middle)
	draw_circle(badge, 23.0, TINTS[offer["kind"]], true, -1.0, true)
	draw_texture_rect(ICONS[offer["kind"]], Rect2(badge - Vector2.ONE * 14.0, Vector2.ONE * 28.0), false)
	var pay := str(offer["fare"])
	var pay_at := row.end.x - 12.0 - _width(pay, 22)
	_text(Vector2(pay_at, middle + 8.0), pay, 22, UIStyle.TEXT_PRIMARY)
	draw_texture_rect(Coin, Rect2(pay_at - 26.0, middle - 10.0, 20.0, 20.0), false)
	var room := title_room(pay)
	var left := row.position.x + 68.0
	_text(Vector2(left, middle - 12.0), offer["title"], 19, UIStyle.TEXT_PRIMARY, room)
	_text(Vector2(left, middle + 9.0), offer["detail"], 15, UIStyle.TEXT_DIM, room)
	_text(Vector2(left, middle + 29.0), offer["way"], 15, UIStyle.TEXT_DIM, room)


## How wide a job's lines may be beside `pay`.
func title_room(pay: String) -> float:
	return _row_box(0).size.x - 12.0 - _width(pay, 22) - 34.0 - 68.0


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
