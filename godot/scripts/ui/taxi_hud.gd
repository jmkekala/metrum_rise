# SPDX-License-Identifier: GPL-3.0-or-later

## The taxi's figures (docs/vehicles.md "Jobs"): at the top who rides, where to, the way left and what
## the ride pays; at the top left the money earned; and each payment and tip as it comes in.
extends Control

const UIStyle := preload("res://scripts/ui/ui_style.gd")
const Coin := preload("res://assets/ui/icons/money.svg")

const EDGE := 26.0
const TOTAL_HEIGHT := 38.0
## Where a panel in the same corner starts, clear of the money.
const BELOW_TOTAL := Vector2(EDGE, EDGE + TOTAL_HEIGHT + 12.0)
## Dark enough to read over a bright sky.
const SHELL := Color(0.07, 0.07, 0.07, 0.88)
const POP_S := 2.6
const CARD_HEIGHT := 66.0
const PAD := 26.0
const GAP := 34.0
const ARROW := 26.0
const HEART := 24.0
const HEALTH := Vector2(96.0, 9.0)
const LOAD := Vector2(180.0, 11.0)
const WELL := Color(0.45, 0.80, 0.42)

var _name := ""
var _place := ""
var _left_m := -1.0
var _pay := 0
var _times := 1
var _hold := 0.0
var _bearing := INF
var _health := -1.0
var _done := -1.0
var _load := -1.0
var _total := 0
var _pop := ""
var _pop_note := ""
var _pop_failed := false
var _pop_s := POP_S


func _init() -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	set_process(false)


## Who rides or waves and where to, the metres left (negative: not riding yet), the pay now (0:
## none yet), its multiplier and the share left of the time that holds, and in the air which way it
## is, clockwise from straight ahead, a patient's health, 1 for full (negative: no patient), and the share of
## a yard that is swept, shown for the way left (negative: no yard). An
## empty name hides the card.
func show_ride(person: String, place: String, left_m := -1.0, pay := 0, times := 1, hold := 0.0,
		bearing := INF, health := -1.0, done := -1.0) -> void:
	var swept := floorf(done * 100.0)
	var well := snappedf(health, 0.01)
	var shown := -1.0 if left_m < 0.0 else snappedf(left_m, 10.0)
	var held := snappedf(hold, 0.005)
	var turned := snappedf(bearing, 0.03) if is_finite(bearing) else INF
	if [person, place, shown, pay, times, held, turned, well, swept] == [_name, _place, _left_m, _pay, _times, _hold, _bearing, _health, _done]:
		return
	_done = swept
	_bearing = turned
	_health = well
	_name = person
	_place = place
	_left_m = shown
	_pay = pay
	_times = times
	_hold = held
	queue_redraw()


## How full the garbage truck is, 1 for full; negative hides it.
func show_load(share: float) -> void:
	if share != _load:
		_load = share
		queue_redraw()


func show_total(total: int) -> void:
	_total = total
	queue_redraw()


## Money coming in, with a short note under it.
func show_money(amount: int, note: String) -> void:
	_show_pop("+%d" % amount, note, false)


## A job that failed, and in a few words why.
func show_failed(why: String) -> void:
	_show_pop("Mission failed", why, true)


func _show_pop(line: String, note: String, failed: bool) -> void:
	_pop = line
	_pop_failed = failed
	_pop_note = note
	_pop_s = 0.0
	set_process(true)


func _process(delta: float) -> void:
	_pop_s += delta
	if _pop_s >= POP_S:
		set_process(false)
	queue_redraw()


func _draw() -> void:
	var unit := UIStyle.ui_scale()
	var wide := size.x / unit
	draw_set_transform(Vector2.ZERO, 0.0, Vector2.ONE * unit)
	if _name != "":
		_card(wide * 0.5)
	elif _load >= 0.0:
		_draw_load(wide * 0.5)
	if _total > 0:
		var width := 24.0 + 8.0 + _width(str(_total), 24)
		var box := Rect2(EDGE, EDGE, width + 32.0, TOTAL_HEIGHT)
		_shell(box, 1.0)
		_coin(Vector2(box.position.x + 16.0, box.get_center().y), 22.0, 1.0)
		_text(Vector2(box.position.x + 48.0, box.position.y + 27.0), str(_total), 24, UIStyle.TEXT_PRIMARY)
	if _pop_s < POP_S:
		# It springs up, stays and floats away.
		var grown := 1.0 - pow(1.0 - minf(_pop_s / 0.25, 1.0), 3.0)
		var alpha := 1.0 - smoothstep(POP_S * 0.7, POP_S, _pop_s)
		var middle := Vector2(wide * 0.5, size.y / unit * 0.3 - 30.0 * (1.0 - alpha))
		var letters := int(lerpf(30.0, 56.0, grown))
		var note := _width(_pop_note, 22)
		var coin := 0.0 if _pop_failed else letters * 1.05
		var inner := coin + _width(_pop, letters)
		var box := Rect2(0.0, middle.y, maxf(inner, note) + 60.0, letters * 1.4 + (36.0 if note > 0.0 else 6.0))
		box.position.x = middle.x - box.size.x * 0.5
		_shell(box, alpha)
		if not _pop_failed:
			_coin(Vector2(middle.x - inner * 0.5, box.position.y + letters * 0.76), letters * 0.8, alpha)
		_text(Vector2(middle.x - inner * 0.5 + coin, box.position.y + letters * 1.12), _pop, letters,
			Color(UIStyle.TEXT_PRIMARY if _pop_failed else UIStyle.SIGN_YELLOW, alpha))
		_text(Vector2(middle.x - note * 0.5, box.end.y - 14.0), _pop_note, 22, Color(UIStyle.TEXT_PRIMARY, alpha))


# The name over the destination, then the way left, then the pay with its multiplier.
func _card(middle: float) -> void:
	var way := ""
	if _left_m >= 0.0:
		way = "%d m" % int(_left_m) if _left_m < 1000.0 else "%.1f km" % (_left_m / 1000.0)
	if _done >= 0.0:
		way = "%d %%" % int(_done)
	var who := maxf(_width(_name, 18), _width(_place, 27))
	var width := who + PAD * 2.0
	var arrow := ARROW + 14.0 if is_finite(_bearing) else 0.0
	if way != "":
		width += GAP + arrow + _width("000 m", 27)
	if _pay > 0:
		width += GAP + 34.0 + _width(str(_pay), 27) + 14.0 + _width("×0", 27)
	if _health >= 0.0:
		width += GAP + HEART + 10.0 + HEALTH.x
	var box := Rect2(middle - width * 0.5, EDGE, width, CARD_HEIGHT)
	_shell(box, 1.0)
	var x := box.position.x + PAD
	_text(Vector2(x, EDGE + 23.0), _name, 18, UIStyle.TEXT_PRIMARY)
	_text(Vector2(x, EDGE + 54.0), _place, 27, UIStyle.TEXT_PRIMARY)
	if way == "":
		return
	x += who + GAP
	if arrow > 0.0:
		_arrow(Vector2(x + ARROW * 0.5, EDGE + CARD_HEIGHT * 0.5))
		x += arrow
	_text(Vector2(x, EDGE + 43.0), way, 27, UIStyle.TEXT_PRIMARY)
	if _pay == 0:
		return
	x += _width("000 m", 27) + GAP
	if _health >= 0.0:
		_draw_health(Vector2(x, EDGE + CARD_HEIGHT * 0.5))
		x += HEART + 10.0 + HEALTH.x + GAP
	var pay_x := x
	_coin(Vector2(x, EDGE + CARD_HEIGHT * 0.5), 25.0, 1.0)
	x += 34.0
	_text(Vector2(x, EDGE + 43.0), str(_pay), 27, UIStyle.TEXT_PRIMARY)
	x += _width(str(_pay), 27) + 14.0
	_text(Vector2(x, EDGE + 43.0), "×%d" % _times, 27, UIStyle.SIGN_YELLOW if _times > 1 else UIStyle.TEXT_DIM)
	if _hold > 0.0:
		# Runs out as the multiplier is about to drop.
		var bar := Rect2(pay_x, EDGE + 52.0, x + _width("×0", 27) - pay_x, 4.0)
		draw_rect(bar, Color(UIStyle.TEXT_DIM, 0.25))
		draw_rect(Rect2(bar.position, Vector2(bar.size.x * _hold, bar.size.y)), UIStyle.SIGN_YELLOW)


# A heart and how full it still is, from `at`, its left middle.
func _draw_health(at: Vector2) -> void:
	var colour := UIStyle.SIGN_RED.lerp(UIStyle.SIGN_YELLOW, clampf(_health * 2.0, 0.0, 1.0)).lerp(
		WELL, clampf(_health * 2.0 - 1.0, 0.0, 1.0))
	var points := PackedVector2Array()
	for i in 28:
		var turn := TAU * i / 28.0
		points.append(at + Vector2(HEART * 0.5, -1.0) + HEART / 34.0 * Vector2(16.0 * pow(sin(turn), 3.0),
			-(13.0 * cos(turn) - 5.0 * cos(2.0 * turn) - 2.0 * cos(3.0 * turn) - cos(4.0 * turn))))
	draw_colored_polygon(points, colour)
	var bar := Rect2(at + Vector2(HEART + 10.0, -HEALTH.y * 0.5), HEALTH)
	draw_rect(bar, Color(UIStyle.TEXT_DIM, 0.25))
	draw_rect(Rect2(bar.position, Vector2(bar.size.x * _health, bar.size.y)), colour)


func _draw_load(middle: float) -> void:
	var share := "%d %%" % roundi(_load * 100.0)
	var width := PAD * 2.0 + LOAD.x + 16.0 + _width("100 %", 24)
	var box := Rect2(middle - width * 0.5, EDGE, width, TOTAL_HEIGHT + 8.0)
	_shell(box, 1.0)
	var bar := Rect2(box.position.x + PAD, box.get_center().y - LOAD.y * 0.5, LOAD.x, LOAD.y)
	draw_rect(bar, Color(UIStyle.TEXT_DIM, 0.25))
	draw_rect(Rect2(bar.position, Vector2(bar.size.x * _load, bar.size.y)), UIStyle.SIGN_YELLOW)
	_text(Vector2(box.end.x - PAD - _width(share, 24), box.get_center().y + 8.0), share, 24, UIStyle.TEXT_PRIMARY)


func _arrow(middle: Vector2) -> void:
	var points := PackedVector2Array()
	for point: Vector2 in [Vector2(0.0, -0.5), Vector2(0.4, 0.45), Vector2(0.0, 0.25), Vector2(-0.4, 0.45)]:
		points.append(middle + (point * ARROW).rotated(_bearing))
	draw_colored_polygon(points, UIStyle.SIGN_YELLOW)


func _width(text: String, letters: int) -> float:
	return get_theme_default_font().get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1, letters).x


func _text(at: Vector2, text: String, letters: int, colour: Color) -> void:
	draw_string(get_theme_default_font(), at, text, HORIZONTAL_ALIGNMENT_LEFT, -1, letters, colour)


func _shell(box: Rect2, alpha: float) -> void:
	var shell := StyleBoxFlat.new()
	shell.bg_color = Color(SHELL, SHELL.a * alpha)
	shell.set_corner_radius_all(int(minf(box.size.y * 0.5, 33.0)))
	draw_style_box(shell, box)


# The coin from `at`, its left middle.
func _coin(at: Vector2, wide: float, alpha: float) -> void:
	draw_texture_rect(Coin, Rect2(at.x, at.y - wide * 0.5, wide, wide), false, Color(1.0, 1.0, 1.0, alpha))
