# SPDX-License-Identifier: GPL-3.0-or-later

## Top-down road tile art, using the builder's glyphs and Rust's per-part widths (a gravel road is
## one surface under its lanes' arrows, `ROAD-148`), with corner
## badges for what the lanes alone do not show at tile size: a parking sign top-left for kerbside
## parking (`PARK-05`) and a turn arrow per side top-right for turn pockets (`ROAD-128`). Geometry
## is prepared once per type refresh; painting is O(parts), independent of world population.
extends RefCounted

const Glyph = preload("res://scripts/ui/road_builder/road_part_glyph.gd")
const UIStyle = preload("res://scripts/ui/ui_style.gd")

var _parts: Array = []
var _widths := PackedFloat32Array()
var _total := 0.0
# The type's turn pockets: left, right.
var _pockets := [false, false]
var _parking := false
var _gravel := false

## Uses a get_road_types entry, including the widths shared with check_road_layout.
func setup(type: Dictionary) -> void:
	_parts = Array(type.get("parts", [])).duplicate()
	_widths = type.get("part_widths_m", PackedFloat32Array())
	# As in RoadBuilderStrip, rural roads show Rust's shoulder allowance at both edges.
	var shoulder := 0.5 * (float(type.get("total_m", 0.0)) - float(type.get("carriageway_m", 0.0)))
	if not bool(type.get("sidewalks", true)) and shoulder > 0.0:
		_parts.push_front({"kind": "shoulder"})
		_parts.append({"kind": "shoulder"})
		var widths := PackedFloat32Array([shoulder])
		widths.append_array(_widths)
		widths.append(shoulder)
		_widths = widths
	_total = 0.0
	for width in _widths:
		_total += width
	var pockets: Dictionary = type.get("pockets", {})
	_pockets = [bool(pockets.get("left", false)), bool(pockets.get("right", false))]
	_parking = int(type.get("parking", 0)) & 3 != 0
	_gravel = bool(type.get("gravel", false))

## Whether this is a walkway or a path rather than a road for cars.
func is_path() -> bool:
	return _parts.size() == 1 and String(_parts[0].get("kind", "")) == "footpath"

## Draws each surface and directional glyph inside `rect`, at most `most_px_per_m` to the metre:
## the cap keeps the footpath from looking as wide as a four-lane road, and one cap for a row of
## pictures shows their widths to one scale. A `numbered` tile has its number key where the
## parking badge goes; its lanes are large enough to show the parking themselves.
func paint(canvas: CanvasItem, rect: Rect2, most_px_per_m := 7.0, numbered := false) -> void:
	if _total <= 0.0 or _parts.size() != _widths.size():
		return
	var px_per_m := minf(rect.size.x / _total, most_px_per_m)
	var x := rect.get_center().x - _total * px_per_m * 0.5
	if _gravel:
		Glyph.draw_gravel_road(canvas, Rect2(x, rect.position.y, _total * px_per_m, rect.size.y))
	for index in _parts.size():
		var band := Rect2(x, rect.position.y, _widths[index] * px_per_m, rect.size.y)
		var kind := String(_parts[index].get("kind", ""))
		if not _gravel:
			Glyph.draw_surface(canvas, band, _parts[index])
		if kind in ["car_lane", "sidewalk", "footpath", "parking"]:
			var side := minf(band.size.x - 2.0, 20.0)
			if side > 2.0:
				var box := Rect2(band.get_center() - Vector2.ONE * side * 0.5, Vector2.ONE * side)
				if not _gravel:
					Glyph.draw_glyph(canvas, box, _parts[index])
				elif kind == "car_lane":
					Glyph.draw_arrow(canvas, box.grow(-side * 0.18), bool(_parts[index].get("forward", true)))
		x = band.end.x
	var side := roundf(minf(rect.size.x, rect.size.y) * 0.26)
	if _parking and not numbered:
		var badge := _paint_badge(canvas, rect, side, 1, false)
		var sign := Rect2(badge.position + Vector2.ONE * 2.0, Vector2.ONE * side)
		Glyph.draw_glyph(canvas, sign.grow(-side * 0.08), {"kind": "parking"})
	if _pockets[0] or _pockets[1]:
		var sides := [0, 1].filter(func(i: int): return _pockets[i])
		var badge := _paint_badge(canvas, rect, side, sides.size(), true)
		for slot in sides.size():
			var box := Rect2(badge.position + Vector2(2.0 + slot * side, 2.0), Vector2.ONE * side)
			paint_turn_arrow(canvas, box.grow(-side * 0.12), sides[slot] == 1)

# A dark rounded badge of `slots` squares of `side` px at the tile's top-right or top-left corner,
# overhanging the art slightly; returns its rect.
func _paint_badge(canvas: CanvasItem, rect: Rect2, side: float, slots: int, right: bool) -> Rect2:
	var size := Vector2(side * slots + 4.0, side + 4.0)
	var x := rect.end.x - size.x + 3.0 if right else rect.position.x - 3.0
	var badge := Rect2(Vector2(x, rect.position.y - 3.0), size)
	var style := StyleBoxFlat.new()
	style.bg_color = Color(0.07, 0.08, 0.10, 0.92)
	style.border_color = Color(UIStyle.HUD_ACCENT, 0.8)
	style.set_border_width_all(1)
	style.set_corner_radius_all(int(side * 0.3))
	style.anti_aliasing = true
	canvas.draw_style_box(style, badge)
	return badge

## An L-shaped turn arrow in `box`, up and then left or right (`right`) with its head, in the
## HUD accent; the road type card's pocket chip draws the same.
static func paint_turn_arrow(canvas: CanvasItem, box: Rect2, right: bool) -> void:
	var s := box.size.x
	var dir := 1.0 if right else -1.0
	var stem_x := box.get_center().x - dir * s * 0.22
	var bend := box.position.y + s * 0.38
	var tip := Vector2(stem_x + dir * s * 0.62, bend)
	var width := maxf(1.5, s * 0.14)
	var colour := UIStyle.HUD_ACCENT
	canvas.draw_polyline(PackedVector2Array([Vector2(stem_x, box.end.y), Vector2(stem_x, bend),
		tip - Vector2(dir * s * 0.2, 0.0)]), colour, width, true)
	var head := s * 0.26
	canvas.draw_colored_polygon(PackedVector2Array([tip, tip + Vector2(-dir * head, -head),
		tip + Vector2(-dir * head, head)]), colour)
