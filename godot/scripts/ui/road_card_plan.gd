# SPDX-License-Identifier: GPL-3.0-or-later

## A road section in metres, shared by the large drawing and the type tiles.
## Rotate the whole plan so lane arrows and kerbs always agree.
extends Control

const Glyph = preload("res://scripts/ui/road_builder/road_part_glyph.gd")
const Thumbnail = preload("res://scripts/ui/hud_road_thumbnail.gd")
const UIStyle = preload("res://scripts/ui/ui_style.gd")
const GRASS := Color("7d9450")
const ROAD := Color("5b5f61")
const WALK := Color("b9b2a6")
const PAINT := Color("f1efe8")
const GLASS := Color("23292c")

var section: Dictionary
var flipped := false:
	set(value):
		flipped = value
		queue_redraw()
var _small: bool
var _bands: Array = []
var _width := 0.0

func _init(small := false) -> void:
	_small = small
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	clip_contents = true
	custom_minimum_size.y = UIStyle.scaled_px(58 if small else 112)

func setup(data: Dictionary, lane_m: float) -> void:
	section = data
	_bands.clear()
	_width = 0.0
	queue_redraw()
	if data.is_empty():
		return
	var cycling := int(data.get("cycling", 0))
	if data.has("footpath_width_m"):
		_path(data.footpath_width_m, cycling != 0, cycling == 1)
		return
	var median := float(data.get("median_width", 0))
	var parking := int(data.get("parking", 0))
	var lanes := int(data.fwd_lanes) + int(data.bkw_lanes)
	var carriageway := float(data.get("carriageway_m", data.get("width", lanes * lane_m)))
	var bay := (carriageway - median - lanes * lane_m) / (2 if parking == 3 else 1)
	var walks := int(data.get("sidewalks", 3))
	for side in 2:
		var bit := 1 << side
		var pavement := float(data.get("sidewalk_left_m" if side == 0 else "sidewalk_right_m", 0))
		if side == 0:
			_kerb(walks & bit, pavement, cycling & bit, false, bay if parking & bit else 0.0)
		var count := int(data.bkw_lanes if side == 0 else data.fwd_lanes)
		var turns: Dictionary = data.get("start_turns" if side == 0 else "end_turns", {})
		for i in count:
			var lane := i if side == 1 else count - 1 - i
			var turn := 0
			if lane == 0 and turns.get("left", false):
				turn = -1
			elif lane == count - 1 and turns.get("right", false):
				turn = 1
			_add("lane", lane_m, 1 if side == 1 else -1, turn)
		if side == 0 and median > 0:
			_add("median", median, data.median_style)
		if side == 1:
			_kerb(walks & bit, pavement, cycling & bit, true, bay if parking & bit else 0.0)

func _kerb(walk: int, width: float, cycle: int, right: bool, bay: float) -> void:
	if right:
		_add("parking", bay, 1)
	if walk:
		_path(width, cycle != 0, right)
	else:
		_add("shoulder", 0.75)
	if not right:
		_add("parking", bay, -1)

func _path(width: float, cycle: bool, left: bool) -> void:
	if cycle and left:
		_add("bike", width * 0.5)
	_add("walk", width * 0.5 if cycle else width)
	if cycle and not left:
		_add("bike", width * 0.5)

func _add(kind: String, metres: float, direction := 0, turn := 0) -> void:
	if metres > 0:
		_bands.append([kind, metres, direction, turn])
		_width += metres

func _draw() -> void:
	if _width <= 0:
		return
	var s := UIStyle.ui_scale()
	var k := minf(17 * s, (size.x - (8 if _small else 28) * s) / _width)
	if k <= 0:
		return
	draw_set_transform(size if flipped else Vector2.ZERO, PI if flipped else 0.0)
	draw_rect(Rect2(Vector2.ZERO, size), GRASS)
	var x := (size.x - _width * k) * 0.5
	var last := ""
	for band: Array in _bands:
		var box := Rect2(x, 0, band[1] * k, size.y)
		var kind: String = band[0]
		match kind:
			"median":
				if band[2] != Glyph.GRASS:
					Glyph.draw_surface(self, box, {"kind": "median", "style": band[2]})
			"shoulder":
				Glyph.draw_surface(self, box, {"kind": "shoulder"})
			"lane":
				draw_rect(box, ROAD)
				_arrow(box, band[2], band[3], s * (0.42 if _small else 1.0))
			"parking":
				draw_rect(box, ROAD)
				if band[2] < 0:
					_car(box, size.y * 0.48, Color("8d2f2b"))
					_car(box, size.y * 0.48 - 82 * box.size.x / 33, Color("c9ccca"))
				else:
					_car(box, size.y * 0.22, Color("3d5a73"))
			"walk":
				draw_rect(box, WALK)
			"bike":
				draw_rect(box, Color("8e4a3d"))
				_bike(box, minf(box.size.x / 22, s * (0.45 if _small else 1.2)))
		if last != "":
			_line(x, last, kind, s)
		last = kind
		x = box.end.x
	var pockets: Dictionary = section.get("pockets", {})
	var side := (12 if _small else 24) * s
	for right: bool in [false, true]:
		if pockets.get("right" if right else "left", false):
			var box := Rect2(size.x - 2.3 * side + int(right) * side, 0.2 * side, side, side)
			draw_rect(box, ROAD)
			Thumbnail.paint_turn_arrow(self, box.grow(-side * 0.12), right)

func _line(x: float, last: String, kind: String, s: float) -> void:
	var kerb := (last in ["lane", "parking"]) != (kind in ["lane", "parking"])
	var width := s * (0.8 if _small else 1.5)
	if last == "lane" and kind == "lane":
		draw_dashed_line(Vector2(x, 0), Vector2(x, size.y), PAINT, width, (5 if _small else 13) * s)
	else:
		draw_line(Vector2(x, 0), Vector2(x, size.y), Color("d4d1c8") if kerb else PAINT,
			width * 1.6 if kerb else width)

func _arrow(box: Rect2, direction: int, turn: int, scale_px: float) -> void:
	var c := box.get_center()
	var up := Vector2.UP * direction
	var right := Vector2.RIGHT * direction
	var s := minf(scale_px, box.size.x / 18)
	var stem := c - right * turn * 5 * s
	var tip := c + up * 24 * s if not turn else stem + (up * 6 + right * turn * 12) * s
	var axis := up if not turn else right * turn
	var base := tip - axis * (18 if not turn else 7) * s
	var wing := axis.orthogonal() * (7 if not turn else 5) * s
	draw_line(stem - up * 24 * s, stem + up * 6 * s, PAINT, 3.2 * s, true)
	if turn:
		draw_line(stem + up * 6 * s, base, PAINT, 3.2 * s, true)
	draw_colored_polygon(PackedVector2Array([base - wing, tip, base + wing]), PAINT)

func _car(box: Rect2, y: float, color: Color) -> void:
	var s := box.size.x / 33
	var p := Vector2(box.position.x + 2 * s, y)
	var body := StyleBoxFlat.new()
	body.bg_color = color
	body.set_corner_radius_all(roundi(8 * s))
	draw_style_box(body, Rect2(p, Vector2(29, 66) * s))
	for glass in [[4, 17, 14.5, 14, 25, 17, 23, 25, 6, 25], [6, 51, 23, 51, 25, 57, 14.5, 59, 4, 57],
			[4, 21, 6, 27, 6, 49, 4, 54], [25, 21, 23, 27, 23, 49, 25, 54]]:
		var points := PackedVector2Array()
		for i in range(0, glass.size(), 2):
			points.append(p + Vector2(glass[i], glass[i + 1]) * s)
		draw_colored_polygon(points, GLASS)

func _bike(box: Rect2, s: float) -> void:
	var c := box.get_center()
	for x in [-5, 5]:
		draw_arc(c + Vector2(x, 2) * s, 2.5 * s, 0, TAU, 16, PAINT, s, true)
	var frame := PackedVector2Array()
	for p: Vector2 in [Vector2(-3, -4), Vector2(-1, 2), Vector2(-5, 2), Vector2(-2, -2),
			Vector2(3, -2), Vector2(-1, 2), Vector2(3, -2), Vector2(3, -4), Vector2(5, 2)]:
		frame.append(c + p * s)
	draw_polyline(frame, PAINT, s, true)
