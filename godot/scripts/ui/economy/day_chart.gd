# SPDX-License-Identifier: GPL-3.0-or-later

## The economy window's chart, one place a day: columns up from the zero line, stacked, and down from
## it, or one line. The days' values stay the caller's; the axis takes the room its labels need. The
## day under the pointer lights up and tells its figures in a box inside the chart.
extends Control

const Sheet := preload("res://scripts/ui/economy/sheet.gd")
const Look := preload("res://scripts/ui/build_menu/build_look.gd")
const Card := preload("res://scripts/ui/building_card.gd")

const LETTERS := 15.0
const COLUMN := 24.0
const ROUND: Array[float] = [1.0, 1.2, 1.5, 2.0, 2.5, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0]

var _days := PackedInt64Array()
# Each `[colour, values]`: columns up, columns down, or the line alone.
var _up: Array = []
var _down: Array = []
var _line := PackedFloat64Array()
# A value's text on the axis; the rows `[name, text]` of a day by its place.
var _axis := Callable()
var _tell := Callable()
var _hover := -1


func _init(height: float) -> void:
	custom_minimum_size.y = Sheet.px(height)
	mouse_filter = Control.MOUSE_FILTER_PASS
	mouse_exited.connect(_point_at.bind(-1))


func show_columns(days: PackedInt64Array, up: Array, down: Array, axis: Callable, tell: Callable) -> void:
	_up = up
	_down = down
	_line = PackedFloat64Array()
	_show(days, axis, tell)


func show_line(days: PackedInt64Array, values: PackedFloat64Array, axis: Callable, tell: Callable) -> void:
	_up = []
	_down = []
	_line = values
	_show(days, axis, tell)


func _show(days: PackedInt64Array, axis: Callable, tell: Callable) -> void:
	if days != _days:
		_hover = -1
	_days = days
	_axis = axis
	_tell = tell
	queue_redraw()


## The next round number from `value` up.
static func round_up(value: float) -> float:
	if value <= 0.0:
		return 0.0
	var power := pow(10.0, floorf(log(value) / log(10.0) + 1e-9))
	for step in ROUND:
		if step * power >= value * (1.0 - 1e-9):
			return step * power
	return 10.0 * power


## The values the axis names, from the top.
func ticks() -> PackedFloat64Array:
	if not _line.is_empty():
		var high := _line[0]
		var low := _line[0]
		for value in _line:
			high = maxf(high, value)
			low = minf(low, value)
		var step := round_up((high - low if high > low else maxf(absf(high), 1.0)) * 0.5)
		low = floorf(low / step) * step
		high = ceilf(high / step) * step
		return PackedFloat64Array([high if high > low else low + step, low])
	var top := round_up(_most(_up))
	var bottom := round_up(_most(_down))
	if not _down.is_empty():
		if top == 0.0 and bottom == 0.0:
			return PackedFloat64Array([1.0, 0.0])
		var named := PackedFloat64Array([top, 0.0, -bottom])
		if top == 0.0:
			named.remove_at(0)
		elif bottom == 0.0:
			named.remove_at(2)
		return named
	return PackedFloat64Array([top, top * 0.5, 0.0]) if top > 0.0 else PackedFloat64Array([1.0, 0.0])


# The tallest of the days' stacks; a refund that makes a day's expense negative has no height.
func _most(stack: Array) -> float:
	var most := 0.0
	for day in _days.size():
		var all := 0.0
		for part: Array in stack:
			all += maxf(part[1][day], 0.0)
		most = maxf(most, all)
	return most


func _colour(name: String) -> Color:
	return get_theme_color(name, Sheet.COLOURS)


func _axis_width() -> float:
	var wide := 0.0
	for value in ticks():
		wide = maxf(wide, _wide(_axis.call(value)))
	return wide + Sheet.px(9.0)


func _wide(text: String, font: Font = Card.FontRegular) -> float:
	return ceilf(font.get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1, Sheet.px(LETTERS)).x)


func _gui_input(event: InputEvent) -> void:
	if event is InputEventMouseMotion:
		var left := _axis_width()
		var place := floori((event.position.x - left) / maxf(size.x - left, 1.0) * _days.size())
		_point_at(place if event.position.x >= left and place < _days.size() else -1)


func _point_at(day: int) -> void:
	if day != _hover:
		_hover = day
		queue_redraw()


func _draw() -> void:
	if _days.is_empty():
		return
	var letters := Sheet.px(LETTERS)
	var text := _colour("text")
	var named := ticks()
	var top := named[0]
	var bottom := named[named.size() - 1]
	var left := _axis_width()
	var head := Sheet.px(8.0)
	var tall := size.y - Sheet.px(30.0)
	var at := func(value: float) -> float: return roundf(head + (top - value) / (top - bottom) * (tall - head))
	var place := (size.x - left) / _days.size()
	if _hover >= 0:
		draw_rect(Rect2(left + place * _hover, 0.0, place, size.y), _colour("hover"))
	for value in named:
		var is_zero := value == 0.0 and _line.is_empty()
		var y: float = at.call(value)
		draw_rect(Rect2(left, y, size.x - left, Sheet.px(1.0)), text if is_zero else _colour("rule"))
		# The zero line's name comes first where two would touch.
		if is_zero or not (named.has(0.0) and _line.is_empty() and absf(y - at.call(0.0)) < letters):
			var said: String = _axis.call(value)
			draw_string(Card.FontRegular, Vector2(left - Sheet.px(9.0) - _wide(said), y + letters * 0.35), said,
				HORIZONTAL_ALIGNMENT_LEFT, -1, letters, text)
	var wide := roundf(minf(Sheet.px(COLUMN), place - Sheet.px(3.0)))
	for day in _days.size():
		var middle := left + place * (day + 0.5)
		_draw_stack(day, roundf(middle - wide * 0.5), wide, at)
		if _days.size() < 8 or _days[day] % 5 == 0:
			var said := ("Day %d" if _days.size() == 1 else "%d") % _days[day]
			draw_string(Card.FontRegular, Vector2(middle - _wide(said) * 0.5, size.y - Sheet.px(4.0)), said, HORIZONTAL_ALIGNMENT_LEFT, -1, letters, text)
	if not _line.is_empty():
		var points := PackedVector2Array()
		for day in _line.size():
			points.append(Vector2(left + place * (day + 0.5), at.call(_line[day])))
		if points.size() > 1:
			draw_polyline(points, text, _width_of(2.0), true)
		draw_circle(points[-1], _width_of(5.0), _colour("paper"), true, -1.0, true)
		draw_circle(points[-1], _width_of(3.5), text, true, -1.0, true)
	if _hover >= 0:
		_draw_box(left + place * _hover, place)


func _width_of(base: float) -> float:
	return float(Sheet.px(base))


func _draw_stack(day: int, x: float, wide: float, at: Callable) -> void:
	for way in [1.0, -1.0]:
		var stood := 0.0
		for part: Array in _up if way > 0.0 else _down:
			var value := maxf(part[1][day], 0.0)
			if value <= 0.0:
				continue
			var from: float = at.call(stood * way)
			stood += value
			var to: float = at.call(stood * way)
			# A thin gap between the parts of a stack.
			if stood > value and absf(to - from) > 3.0:
				from -= way * Sheet.px(1.0)
			draw_rect(Rect2(x, minf(from, to), wide, maxf(absf(to - from), 1.0)), _colour(part[0]))


# The day's figures beside its place, on the side with room.
func _draw_box(x: float, place: float) -> void:
	var rows: Array = _tell.call(_hover)
	var letters := Sheet.px(LETTERS)
	var line := Sheet.px(21.0)
	var pad := Sheet.px(11.0)
	var title := "Day %d" % _days[_hover]
	var wide := _wide(title, Card.FontSemiBold)
	for row: Array in rows:
		wide = maxf(wide, _wide(row[0]) + Sheet.px(18.0) + _wide(row[1], Card.FontSemiBold))
	var box := Rect2(x + place + Sheet.px(6.0), 0.0, wide + pad * 2.0, line * (rows.size() + 1) + Sheet.px(10.0))
	if box.end.x > size.x:
		box.position.x = maxf(x - Sheet.px(6.0) - box.size.x, 0.0)
	draw_rect(box, Look.DARK_CHOSEN)
	var y := box.position.y + Sheet.px(20.0)
	draw_string(Card.FontSemiBold, Vector2(box.position.x + pad, y), title, HORIZONTAL_ALIGNMENT_LEFT, -1, letters, Look.DARK_INK)
	for row: Array in rows:
		y += line
		draw_string(Card.FontRegular, Vector2(box.position.x + pad, y), row[0], HORIZONTAL_ALIGNMENT_LEFT, -1, letters, Look.DARK_INK)
		draw_string(Card.FontSemiBold, Vector2(box.end.x - pad - _wide(row[1], Card.FontSemiBold), y), row[1],
			HORIZONTAL_ALIGNMENT_LEFT, -1, letters, Look.DARK_INK)
