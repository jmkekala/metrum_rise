# SPDX-License-Identifier: GPL-3.0-or-later

## One thing to build or paint: its picture, its name and, when it has them, its size and price.
## `item` is a page's description of it (`build_page.gd`). The digit in the picture's corner is
## its number key.
extends "res://scripts/ui/build_menu/build_button.gd"

const RoadThumbnail = preload("res://scripts/ui/hud_road_thumbnail.gd")
const RoadPartGlyph = preload("res://scripts/ui/road_builder/road_part_glyph.gd")
const UIStyle = preload("res://scripts/ui/ui_style.gd")
const SoundScript = preload("res://scripts/audio/sound.gd")

## [tile width, picture height, name size, centred] by an item's `shape`.
const SHAPES := {
	"building": [130.0, 66.0, 13.5, false],
	"road": [112.0, 48.0, 13.0, false],
	"small": [84.0, 46.0, 12.5, true],
}
const PAD := 3.0
const META := 13.0
## All car roads share this scale, so a wide road looks wide; a path alone is drawn larger.
const ROAD_PX_PER_M := 4.6
const PATH_PX_PER_M := 8.0

var item: Dictionary
var number := "":
	set(value):
		number = value
		queue_redraw()
var _name := TextParagraph.new()

static func make(of: Dictionary) -> Button:
	var made: Button = new()
	made.item = of
	made.text = of["name"]
	if of.has("sound"):
		made.set_meta(SoundScript.HOVER_META, of["sound"])
	if of.has("card"):
		made.set_meta(Tooltip.CARD_META, of["card"])
		Tooltip.new().attach(made)
	elif of.has("key_cap"):
		made.explain("", of["key_cap"])
	made.size_flags_vertical = Control.SIZE_FILL
	made.remeasure()
	return made

func measured() -> Vector2:
	if item.is_empty():
		return Vector2.ZERO
	var shape: Array = SHAPES[item["shape"]]
	var width := Look.px(shape[0])
	_name.clear()
	_name.width = width - 2.0 * Look.px(PAD + 1)
	_name.alignment = HORIZONTAL_ALIGNMENT_CENTER if shape[3] else HORIZONTAL_ALIGNMENT_LEFT
	_name.break_flags = TextServer.BREAK_WORD_BOUND | TextServer.BREAK_MANDATORY
	_name.line_spacing = -Look.px(3)
	# "(20 bays)" stays on one line.
	var parts := String(item["name"]).split("(", true, 1)
	var shown := parts[0] if parts.size() == 1 else parts[0] + "(" + parts[1].replace(" ", "\u00a0")
	_name.add_string(shown, Look.FontSemiBold, Look.font_size(shape[2]))
	var height := Look.px(PAD) + Look.px(shape[1]) + Look.px(2) + ceilf(_name.get_size().y) + Look.px(5)
	if _has_meta_line():
		height += Look.px(16)
	return Vector2(width, height)

func _has_meta_line() -> bool:
	return item.has("size") or item.has("price")

func _draw() -> void:
	if item.is_empty():
		return
	var shape: Array = SHAPES[item["shape"]]
	var removes: bool = item.get("removes", false)
	if chosen:
		draw_rect(Rect2(Vector2.ZERO, size), Look.color("chosen"))
		draw_rect(Rect2(0, size.y - Look.px(3), size.x, Look.px(3)), UIStyle.SIGN_RED if removes else UIStyle.HUD_ACCENT)
	elif is_hovered():
		draw_rect(Rect2(Vector2.ZERO, size), Look.color("hover"))
	var pad := Look.px(PAD)
	var picture := Rect2(pad, pad, size.x - 2.0 * pad, Look.px(shape[1]))
	paint_picture(self, picture, item)
	if not number.is_empty():
		var box := Rect2(picture.position, Vector2.ONE * Look.px(14))
		draw_rect(box, Look.color("chosen" if chosen else "sheet"))
		Look.draw_line_of(self, number, box, 11, Look.color("chosen_ink" if chosen else "ink"), HORIZONTAL_ALIGNMENT_CENTER)
	var ink := Look.color("chosen_ink" if chosen else ("dim" if item.get("faded", false) else "ink"))
	_name.draw(get_canvas_item(), Vector2(pad + Look.px(1), picture.end.y + Look.px(2)), ink)
	if _has_meta_line():
		var line := Rect2(pad + Look.px(1), picture.end.y + Look.px(2) + ceilf(_name.get_size().y),
			picture.size.x - Look.px(2), Look.px(16))
		Look.draw_line_of(self, item.get("size", ""), line, META, ink, HORIZONTAL_ALIGNMENT_LEFT, Look.FontRegular)
		Look.draw_line_of(self, item.get("price", ""), line, META, price_ink(item, chosen), HORIZONTAL_ALIGNMENT_RIGHT)

## The colour of an item's price: red when the city has less.
static func price_ink(of: Dictionary, on_chosen := false) -> Color:
	if float(of.get("cost", 0.0)) > Look.money:
		return Look.color("chosen_bad" if on_chosen else "bad")
	return Look.color("chosen_ink" if on_chosen else "ink")

## Draws an item's picture over `rect`: a road seen from above, a building's or a plant's picture,
## or an icon on its ground.
static func paint_picture(canvas: CanvasItem, rect: Rect2, of: Dictionary) -> void:
	if of.has("road"):
		canvas.draw_rect(rect, RoadPartGlyph.GRASS_FILL)
		var road: RoadThumbnail = of["road"]
		var per_m := PATH_PX_PER_M if road.is_path() else ROAD_PX_PER_M
		road.paint(canvas, rect, per_m * Look.scale, true)
	elif of.get("waiting", false):
		canvas.draw_rect(rect, Look.color("backdrop"))
	elif of.get("photo") != null:
		canvas.draw_rect(rect, Look.color("backdrop"))
		Look.draw_covering(canvas, of["photo"], rect)
	elif of.get("picture") != null:
		canvas.draw_rect(rect, Look.color("backdrop"))
		Look.draw_contained(canvas, of["picture"], rect)
	else:
		canvas.draw_rect(rect, Look.NO_STOCK if of.get("faded", false) else of.get("ground", Look.DARK))
		var side := minf(rect.size.y * 0.76, Look.px(44))
		Look.draw_contained(canvas, Look.icon(of.get("icon", "other")),
			Rect2(rect.get_center() - Vector2.ONE * side * 0.5, Vector2.ONE * side), Color(1, 1, 1, 0.55 if of.get("faded", false) else 1.0))
