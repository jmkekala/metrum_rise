# SPDX-License-Identifier: GPL-3.0-or-later

## The build menu's look: the building card's concrete sheet by day and its dark one by night, in
## one place for the sheets' theme and for the controls that draw themselves. `scale` is the UI
## scale, read once per change; the menu gives its controls a new `theme()` when either changes,
## which makes them measure and draw again.
extends RefCounted

const FontRegular = preload("res://assets/ui/fonts/OpenSans_SemiCondensed-Regular.ttf")
const FontSemiBold = preload("res://assets/ui/fonts/OpenSans_SemiCondensed-SemiBold.ttf")
const UIStyle = preload("res://scripts/ui/ui_style.gd")
const ICON_DIR := "res://assets/ui/icons/menu/"

const DAY := {
	"sheet": Color("e3e5df"), "ink": Color("15191b"), "dim": Color("566064"), "rule": Color("15191b30"),
	"hover": Color("15191b1c"), "chosen": Color("15191b"), "chosen_ink": Color.WHITE, "bad": Color("c01525"),
	"chosen_bad": Color("ff8088"), "backdrop": Color("c6cbc2"),
	"housing": Color("25633c"), "commercial": Color("274f93"), "industrial": Color("655308"),
}
const NIGHT := {
	"sheet": Color("2a3032"), "ink": Color("edf0ed"), "dim": Color("a9b3b5"), "rule": Color("ffffff2b"),
	"hover": Color("ffffff1c"), "chosen": Color("edf0ed"), "chosen_ink": Color("15191b"), "bad": Color("ff8088"),
	"chosen_bad": Color("c01525"), "backdrop": Color("4a5356"),
	"housing": Color("8fc3a2"), "commercial": Color("9dbbe9"), "industrial": Color("d3bf72"),
}
## The bar's and the icons' ground, the same by day and night.
const DARK := Color("2a3032")
const DARK_HOVER := Color("40494c")
const DARK_CHOSEN := Color("15191b")
const DARK_INK := Color("edf0ed")
## The ground of a land use no enabled pack has a building for.
const NO_STOCK := Color("8a9391")

static var scale := 1.0
static var night := false
## The city's money: a price above it is red.
static var money := INF

static func color(role: String) -> Color:
	return (NIGHT if night else DAY)[role]

static func px(base: float) -> float:
	return maxf(1.0, roundf(base * scale))

static func font_size(base: float) -> int:
	return maxi(8, roundi(base * scale))

# Kept: a control's drawing does not hold the textures it uses.
static var _icons: Dictionary[String, Texture2D] = {}

## The menu's icon `icon_name`, or the game's other icon of that name (an asset may name one).
static func icon(icon_name: String) -> Texture2D:
	if not _icons.has(icon_name):
		_icons[icon_name] = load(_icon_path(icon_name))
	return _icons[icon_name]

static func has_icon(icon_name: String) -> bool:
	return ResourceLoader.exists(_icon_path(icon_name))

static func _icon_path(icon_name: String) -> String:
	var path := ICON_DIR + icon_name + ".svg"
	return path if ResourceLoader.exists(path) else "res://assets/ui/icons/" + icon_name + ".svg"

## The sheets' theme: the panel, labels in the ink (`Dim` ones quieter) and a thin scroll bar.
static func theme() -> Theme:
	var made := Theme.new()
	made.default_font = FontSemiBold
	made.default_font_size = font_size(14)
	made.set_stylebox("panel", "PanelContainer", _sheet(color("sheet"), 0, 0))
	made.set_type_variation("Strip", "PanelContainer")
	made.set_stylebox("panel", "Strip", _sheet(color("sheet"), 4, 4))
	made.set_type_variation("Bar", "PanelContainer")
	made.set_stylebox("panel", "Bar", _sheet(DARK, 4, 0))
	var line := StyleBoxLine.new()
	line.color = color("rule")
	made.set_stylebox("separator", "HSeparator", line)
	made.set_constant("separation", "HSeparator", int(px(7)))
	made.set_color("font_color", "Label", color("ink"))
	made.set_type_variation("Dim", "Label")
	made.set_color("font_color", "Dim", color("dim"))
	made.set_font("font", "Dim", FontRegular)
	made.set_stylebox("panel", "ScrollContainer", StyleBoxEmpty.new())
	var track := StyleBoxEmpty.new()
	track.content_margin_left = px(3)
	track.content_margin_right = px(3)
	made.set_stylebox("scroll", "VScrollBar", track)
	for state in ["grabber", "grabber_highlight", "grabber_pressed"]:
		var grabber := StyleBoxFlat.new()
		grabber.bg_color = color("dim")
		grabber.bg_color.a = 0.55 if state == "grabber" else 0.9
		made.set_stylebox(state, "VScrollBar", grabber)
	return made

static func _sheet(ground: Color, sides: float, ends: float) -> StyleBoxFlat:
	var sheet := StyleBoxFlat.new()
	sheet.bg_color = ground
	sheet.shadow_color = Color(0, 0, 0, 0.3)
	sheet.shadow_size = int(px(4))
	sheet.shadow_offset = Vector2(0, px(2))
	for side in [SIDE_LEFT, SIDE_RIGHT]:
		sheet.set_content_margin(side, 0.0 if sides == 0.0 else px(sides))
	for side in [SIDE_TOP, SIDE_BOTTOM]:
		sheet.set_content_margin(side, 0.0 if ends == 0.0 else px(ends))
	return sheet

## Draws `picture` inside `rect`, whole, centred.
static func draw_contained(canvas: CanvasItem, picture: Texture2D, rect: Rect2, tint := Color.WHITE) -> void:
	var fit := minf(rect.size.x / picture.get_width(), rect.size.y / picture.get_height())
	var size := picture.get_size() * fit
	canvas.draw_texture_rect(picture, Rect2(rect.get_center() - size * 0.5, size), false, tint)

## Draws `picture` over all of `rect`, cutting what does not fit.
static func draw_covering(canvas: CanvasItem, picture: Texture2D, rect: Rect2) -> void:
	var fit := minf(picture.get_width() / rect.size.x, picture.get_height() / rect.size.y)
	var cut := rect.size * fit
	canvas.draw_texture_rect_region(picture, rect, Rect2((picture.get_size() - cut) * 0.5, cut))

## Draws one line of `text` in `rect`, centred up and down, from its left, middle or right.
static func draw_line_of(canvas: CanvasItem, text: String, rect: Rect2, size: float, tint: Color,
		align := HORIZONTAL_ALIGNMENT_LEFT, font: Font = FontSemiBold) -> void:
	var points := font_size(size)
	var baseline := rect.get_center().y + (font.get_ascent(points) - font.get_descent(points)) * 0.5
	canvas.draw_string(font, Vector2(rect.position.x, roundf(baseline)), text, align, rect.size.x, points, tint)

static func text_width(text: String, size: float, font: Font = FontSemiBold) -> float:
	return ceilf(font.get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size(size)).x)
