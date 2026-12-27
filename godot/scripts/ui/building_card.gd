# SPDX-License-Identifier: GPL-3.0-or-later

## The building inspector's card: a plain concrete sheet, light by day and dark by night, with its
## labels in the zone's colour. `build` turns a borderless Window into the card (the title drags
## it, × closes it); an instance then adds the parts from top to bottom: rows (a label over a
## value, countable marks, a figure at the right), one-line rows, notices, cells three to a line
## and controls. A row that needs the player turns yellow, a broken building's notice red.
##
## Nothing here belongs to one building: the marks are one white SVG per resource type
## (`assets/ui/icons/marks/`, named by the resource id; a type without one gets the plain box) and
## one figure per person. Built on opening and on each refresh, not per frame.
extends RefCounted

const UIStyle = preload("res://scripts/ui/ui_style.gd")
const FontRegular = preload("res://assets/ui/fonts/OpenSans_SemiCondensed-Regular.ttf")
const FontSemiBold = preload("res://assets/ui/fonts/OpenSans_SemiCondensed-SemiBold.ttf")
const FontBold = preload("res://assets/ui/fonts/OpenSans_SemiCondensed-Bold.ttf")
const MARK_DIR := "res://assets/ui/icons/marks/"

enum Tone { PLAIN, WARN, BROKEN }

## The sheet's width at UI scale 1, and the transparent margin its shadow falls on.
const SHEET_WIDTH := 292
const SHADOW_PAD := 10
const PAD := 14
## Homes and businesses alike show at most this many days of a stock as marks.
const SHELF_DAYS := 7
## Above this many people a row shows only the number.
const PEOPLE_MAX := 12

const DAY := {"bg": Color("e3e5df"), "text": Color("15191b"), "rule": Color("15191b30")}
const NIGHT := {"bg": Color("2a3032"), "text": Color("edf0ed"), "rule": Color("ffffff2b")}
## The labels' colour by zone, by day and by night; any other zone takes "utility".
const INKS := {
	"residential": [Color("25633c"), Color("8fc3a2")],
	"commercial": [Color("274f93"), Color("9dbbe9")],
	"industrial": [Color("655308"), Color("d3bf72")],
	"utility": [Color("1d5a66"), Color("8ccad4")],
}
# Resources that share another one's mark.
const SHARED_MARKS := {"coal": "ore", "iron_ore": "ore"}

var _content: VBoxContainer
var _look: Dictionary

## Fills `content` in `look` (from `look_for`).
func _init(content: VBoxContainer, look: Dictionary) -> void:
	_content = content
	_look = look

## The sheet's colours for a zone: `bg`, `text`, `rule` and `ink`.
static func look_for(zone: String, night: bool) -> Dictionary:
	var look: Dictionary = (NIGHT if night else DAY).duplicate()
	look["ink"] = INKS.get(zone, INKS["utility"])[1 if night else 0]
	return look

## Turns `window` into an empty card and returns its parts: `sheet`, `title`, `subtitle`, `close`
## and `content` (the VBox an instance fills).
static func build(window: Window, width := SHEET_WIDTH) -> Dictionary:
	window.borderless = true
	window.transparent = true
	window.transparent_bg = true
	window.unresizable = true

	var margin := MarginContainer.new()
	margin.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	margin.mouse_filter = Control.MOUSE_FILTER_IGNORE
	for side in ["left", "right", "top", "bottom"]:
		margin.add_theme_constant_override("margin_" + side, _px(SHADOW_PAD))
	window.add_child(margin)

	var sheet := PanelContainer.new()
	sheet.custom_minimum_size.x = _px(width)
	sheet.size_flags_vertical = Control.SIZE_SHRINK_BEGIN
	margin.add_child(sheet)
	var root := VBoxContainer.new()
	root.add_theme_constant_override("separation", 0)
	sheet.add_child(root)

	var header := MarginContainer.new()
	header.add_theme_constant_override("margin_left", _px(PAD))
	header.add_theme_constant_override("margin_right", _px(8))
	header.add_theme_constant_override("margin_bottom", _px(6))
	header.mouse_filter = Control.MOUSE_FILTER_STOP
	header.mouse_default_cursor_shape = Control.CURSOR_MOVE
	header.gui_input.connect(func(event: InputEvent) -> void:
		var motion := event as InputEventMouseMotion
		if motion and (motion.button_mask & MOUSE_BUTTON_MASK_LEFT) != 0:
			window.position += Vector2i(motion.relative.round())
	)
	root.add_child(header)
	var line := HBoxContainer.new()
	line.mouse_filter = Control.MOUSE_FILTER_IGNORE
	header.add_child(line)
	var names := VBoxContainer.new()
	names.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	names.mouse_filter = Control.MOUSE_FILTER_IGNORE
	names.add_theme_constant_override("separation", -_px(2))
	line.add_child(names)
	var title := _text("", 19, FontBold, Color.BLACK)
	title.clip_text = true
	title.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	names.add_child(title)
	var subtitle := _text("", 14, FontRegular, Color.BLACK)
	names.add_child(subtitle)

	var close := Button.new()
	close.icon = load(MARK_DIR + "close.svg") as Texture2D
	close.expand_icon = true
	close.tooltip_text = "Close"
	close.focus_mode = Control.FOCUS_NONE
	close.custom_minimum_size = UIStyle.scaled_vector2(Vector2(23, 23))
	close.size_flags_vertical = Control.SIZE_SHRINK_BEGIN
	close.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	close.texture_filter = CanvasItem.TEXTURE_FILTER_LINEAR_WITH_MIPMAPS
	close.pressed.connect(func() -> void: window.close_requested.emit())
	line.add_child(close)

	var content := VBoxContainer.new()
	content.add_theme_constant_override("separation", 0)
	root.add_child(content)
	return {"sheet": sheet, "title": title, "subtitle": subtitle, "close": close, "content": content}

## Colours the sheet and its header.
static func set_look(parts: Dictionary, look: Dictionary) -> void:
	var style := StyleBoxFlat.new()
	style.bg_color = look["bg"]
	style.shadow_color = Color(0, 0, 0, 0.28)
	style.shadow_size = _px(5)
	style.shadow_offset = Vector2(0, _px(2))
	style.content_margin_top = _px(8)
	style.content_margin_bottom = _px(4)
	(parts["sheet"] as PanelContainer).add_theme_stylebox_override("panel", style)
	var text: Color = look["text"]
	(parts["title"] as Label).add_theme_color_override("font_color", text)
	(parts["subtitle"] as Label).add_theme_color_override("font_color", look["ink"])
	_style_button(parts["close"], look, 6)
	for state in ["normal", "hover", "pressed"]:
		(parts["close"] as Button).add_theme_color_override("icon_%s_color" % state, text)

## A row: `label` over `value`, then `marks` (from `shelf`, `people` or `meter`), then `side` at the
## right, under `side_label` when given. `note` is a line or two under it all, `tip` the row's tooltip.
func row(label: String, value: String, marks: Control = null, side := "", side_label := "",
		tone := Tone.PLAIN, note := "", tip := "") -> void:
	var box := _strip(tone, 3, 4, tip)
	var line := HBoxContainer.new()
	line.mouse_filter = Control.MOUSE_FILTER_IGNORE
	line.add_theme_constant_override("separation", _px(6))
	box.add_child(line)
	var head := _stack(line)
	head.custom_minimum_size.x = _px(94)
	head.add_child(_text(label, 14, FontRegular, _ink(tone)))
	head.add_child(_text(value, 17, FontBold, _body(tone)))
	if marks != null:
		marks.size_flags_vertical = Control.SIZE_SHRINK_CENTER
		marks.modulate = _body(tone)
		line.add_child(marks)
	if not side.is_empty():
		var tail := _stack(line)
		tail.size_flags_horizontal = Control.SIZE_EXPAND | Control.SIZE_SHRINK_END
		tail.size_flags_vertical = Control.SIZE_SHRINK_CENTER
		if not side_label.is_empty():
			tail.add_child(_right(_text(side_label, 14, FontRegular, _ink(tone))))
		tail.add_child(_right(_text(side, 14, FontRegular, _body(tone))))
	if not note.is_empty():
		var under := _text(note, 14, FontRegular, _body(tone))
		under.add_theme_constant_override("line_spacing", -_px(2))
		box.add_child(under)

## A label and its value on one line.
func line(label: String, value: String, tone := Tone.PLAIN, tip := "") -> void:
	var box := HBoxContainer.new()
	box.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_strip(tone, 3, 3, tip).add_child(box)
	var key := _text(label, 14, FontRegular, _ink(tone))
	key.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	box.add_child(key)
	box.add_child(_text(value, 15, FontSemiBold, _body(tone)))

## A state of the whole building, in the card's biggest row type.
func notice(text: String, tone := Tone.WARN) -> void:
	_strip(tone, 4, 5).add_child(_text(text, 15, FontSemiBold, _body(tone)))

## Small facts, three to a line, `[[label, value, tooltip], ...]`; the tooltip may be left out.
## `ruled` sets them apart from what is above.
func cells(facts: Array, ruled := true, ratios := [1.0, 1.0, 1.0]) -> void:
	for start in range(0, facts.size(), 3):
		var box := HBoxContainer.new()
		box.mouse_filter = Control.MOUSE_FILTER_IGNORE
		box.add_theme_constant_override("separation", _px(4))
		_strip(Tone.PLAIN, 4 if start == 0 else 1, 4, "", ruled and start == 0).add_child(box)
		for i in 3:
			var cell := VBoxContainer.new()
			cell.add_theme_constant_override("separation", -_px(3))
			cell.size_flags_horizontal = Control.SIZE_EXPAND_FILL
			cell.size_flags_stretch_ratio = ratios[i]
			box.add_child(cell)
			if start + i >= facts.size():
				cell.mouse_filter = Control.MOUSE_FILTER_IGNORE
				continue
			var fact: Array = facts[start + i]
			cell.tooltip_text = fact[2] if fact.size() > 2 else ""
			cell.add_child(_text(fact[0], 14, FontRegular, _look["ink"]))
			cell.add_child(_text(fact[1], 15, FontSemiBold, _look["text"]))

## A full-width band to fill, for a part that is not made here.
func band(above: float, below: float) -> VBoxContainer:
	return _strip(Tone.PLAIN, above, below)

## A text that leads somewhere: `size` and `font` as given, underlined under the mouse, cut when too long.
func link(size: int, font: Font, pressed: Callable) -> Button:
	var made := _Link.new()
	made.focus_mode = Control.FOCUS_NONE
	made.clip_text = true
	made.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	made.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	made.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	made.add_theme_font_override("font", font)
	UIStyle.set_font_size(made, size)
	for state in ["normal", "hover", "pressed", "focus", "disabled"]:
		made.add_theme_stylebox_override(state, StyleBoxEmpty.new())
	for state in ["font_color", "font_hover_color", "font_pressed_color", "font_hover_pressed_color", "font_disabled_color"]:
		made.add_theme_color_override(state, _look["text"])
	made.pressed.connect(pressed)
	return made

## A button across the sheet, outlined in the zone's colour.
func button(text: String, pressed: Callable) -> Button:
	var made := Button.new()
	made.text = text
	made.focus_mode = Control.FOCUS_NONE
	made.add_theme_font_override("font", FontSemiBold)
	UIStyle.set_font_size(made, 14)
	_style_button(made, _look, 3)
	for state in ["normal", "hover", "pressed"]:
		var outlined := made.get_theme_stylebox(state) as StyleBoxFlat
		outlined.border_color = _look["ink"]
		outlined.set_border_width_all(maxi(1, _px(1)))
		made.add_theme_color_override(
			"font_color" if state == "normal" else "font_%s_color" % state, _look["text"])
	made.pressed.connect(pressed)
	_strip(Tone.PLAIN, 0, 5, "", false).add_child(made)
	return made

## `label`, a 0 to 1 slider and its percentage on one line; returns the slider and its value label.
func slider(label: String, value: float) -> Array:
	var box := HBoxContainer.new()
	box.mouse_filter = Control.MOUSE_FILTER_IGNORE
	box.add_theme_constant_override("separation", _px(8))
	_strip(Tone.PLAIN, 4, 5).add_child(box)
	box.add_child(_text(label, 14, FontRegular, _look["ink"]))
	var made := HSlider.new()
	made.min_value = 0.0
	made.max_value = 1.0
	made.step = 0.01
	made.value = value
	made.focus_mode = Control.FOCUS_NONE
	made.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	made.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	var track := StyleBoxFlat.new()
	track.bg_color = Color(1, 1, 1, 0.17)
	track.content_margin_top = _px(4)
	made.add_theme_stylebox_override("slider", track)
	var filled: StyleBoxFlat = track.duplicate()
	filled.bg_color = Color.WHITE
	made.add_theme_stylebox_override("grabber_area", filled)
	made.add_theme_stylebox_override("grabber_area_highlight", filled)
	# The grabber is the theme's white dot, so the slider is drawn white and tinted.
	made.modulate = _look["ink"]
	box.add_child(made)
	var amount := _right(_text("%.0f%%" % (value * 100.0), 15, FontSemiBold, _look["text"]))
	amount.custom_minimum_size.x = _px(38)
	box.add_child(amount)
	return [made, amount]

## The marks for a stock of `resource` that lasts `days`: a whole mark a day, the last one filled
## as far as it goes, up to `SHELF_DAYS`. `full_days` above zero draws the rest of a full shelf
## faintly; without it only the day being used up has a faint part.
static func shelf(resource: String, days: float, full_days := 0) -> Control:
	var marks := _Marks.new()
	var id: String = SHARED_MARKS.get(resource, resource)
	var path := MARK_DIR + id + ".svg"
	var picture := load(path if ResourceLoader.exists(path) else MARK_DIR + "box.svg") as Texture2D
	var count := clampi(full_days if full_days > 0 else ceili(days), 1, SHELF_DAYS)
	var small := count > 4
	var side := 13.0 if small else 18.0
	for i in count:
		marks.items.append([picture, side, clampf(days - i, 0.0, 1.0)])
	marks.setup(side, side + (3.0 if small else 5.0), side)
	return marks

## A figure for everyone: adults, smaller children, elders with a stick, then `empty` places as
## outlines. Null when there is no one to draw or more than `PEOPLE_MAX`.
static func people(adults: int, children := 0, elders := 0, empty := 0) -> Control:
	var total := adults + children + elders + empty
	if total <= 0 or total > PEOPLE_MAX:
		return null
	var marks := _Marks.new()
	var height := 22.0 if total <= 10 else 18.0
	for group: Array in [["person", adults, 1.0], ["person", children, 0.7], ["elder", elders, 0.94], ["person_empty", empty, 1.0]]:
		for i in int(group[1]):
			marks.items.append([load(MARK_DIR + str(group[0]) + ".svg"), height * float(group[2]), 1.0])
	# The figure is a third of its square picture, so the squares overlap.
	marks.setup(height, height * (0.59 if elders > 0 else 0.5), height * 0.5)
	return marks

## A bar filled to `ratio`.
static func meter(ratio: float) -> Control:
	var bar := _Meter.new()
	bar.ratio = clampf(ratio, 0.0, 1.0)
	bar.mouse_filter = Control.MOUSE_FILTER_IGNORE
	bar.custom_minimum_size = UIStyle.scaled_vector2(Vector2(92, 7))
	return bar

static func _px(base: float) -> int:
	return int(UIStyle.scaled_px(base))

static func _text(text: String, size: int, font: Font, color: Color) -> Label:
	var label := Label.new()
	label.text = text
	label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	label.add_theme_font_override("font", font)
	label.add_theme_color_override("font_color", color)
	UIStyle.set_font_size(label, size)
	return label

static func _right(label: Label) -> Label:
	label.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
	return label

static func _stack(parent: Control) -> VBoxContainer:
	var box := VBoxContainer.new()
	box.mouse_filter = Control.MOUSE_FILTER_IGNORE
	box.add_theme_constant_override("separation", -_px(3))
	parent.add_child(box)
	return box

# Flat, with a faint fill under the mouse.
static func _style_button(target: Button, look: Dictionary, pad: float) -> void:
	for state in ["normal", "hover", "pressed", "focus"]:
		var style := StyleBoxFlat.new()
		style.bg_color = look["rule"] if state in ["hover", "pressed"] else Color.TRANSPARENT
		style.set_content_margin_all(_px(pad))
		target.add_theme_stylebox_override(state, style)

func _ink(tone: Tone) -> Color:
	return _look["ink"] if tone == Tone.PLAIN else _body(tone)

func _body(tone: Tone) -> Color:
	match tone:
		Tone.WARN: return UIStyle.SIGN_BLACK
		Tone.BROKEN: return Color.WHITE
		_: return _look["text"]

# A full-width band of the sheet, with a rule above it when `ruled`; returns the box to fill.
func _strip(tone: Tone, above: float, below: float, tip := "", ruled := true) -> VBoxContainer:
	var band := PanelContainer.new()
	band.set_meta("tone", tone)
	band.tooltip_text = tip
	var style := StyleBoxFlat.new()
	style.bg_color = [Color.TRANSPARENT, UIStyle.SIGN_YELLOW, UIStyle.SIGN_RED][tone]
	if ruled:
		style.border_color = _look["rule"]
		style.border_width_top = maxi(1, _px(1))
	style.content_margin_left = _px(PAD)
	style.content_margin_right = _px(PAD)
	style.content_margin_top = _px(above)
	style.content_margin_bottom = _px(below)
	band.add_theme_stylebox_override("panel", style)
	_content.add_child(band)
	return _stack(band)


# Marks in a line, each `[picture, side, filled]`: drawn solid from its left up to `filled` and
# faint beyond it, standing on one base line. Black and white come from `modulate`.
class _Marks extends Control:
	const FAINT := Color(1, 1, 1, 0.17)
	var items: Array = []
	var _pitch := 0.0
	var _first := 0.0

	# `height`, `pitch` from one mark to the next and the `width` the line takes for its last one,
	# at UI scale 1.
	func setup(height: float, pitch: float, width: float) -> void:
		mouse_filter = Control.MOUSE_FILTER_IGNORE
		texture_filter = CanvasItem.TEXTURE_FILTER_LINEAR_WITH_MIPMAPS
		_pitch = pitch
		_first = width * 0.5
		custom_minimum_size = Vector2(pitch * (items.size() - 1) + width, height) * UIStyle.ui_scale()

	func _draw() -> void:
		var scale_px := UIStyle.ui_scale()
		for i in items.size():
			var picture: Texture2D = items[i][0]
			var side: float = items[i][1] * scale_px
			var filled: float = items[i][2]
			var box := Rect2((_first + _pitch * i) * scale_px - side * 0.5, size.y - side, side, side)
			if filled < 1.0:
				draw_texture_rect(picture, box, false, FAINT)
			if filled > 0.0:
				var source := Rect2(Vector2.ZERO, picture.get_size() * Vector2(filled, 1.0))
				draw_texture_rect_region(picture, Rect2(box.position, Vector2(side * filled, side)), source)


class _Meter extends Control:
	var ratio := 0.0

	func _draw() -> void:
		draw_rect(Rect2(Vector2.ZERO, size), Color(1, 1, 1, 0.17))
		draw_rect(Rect2(Vector2.ZERO, Vector2(size.x * ratio, size.y)), Color.WHITE)


# A button drawn as its text alone, with a line under it while the mouse is on it.
class _Link extends Button:
	func _draw() -> void:
		if not is_hovered() or disabled:
			return
		var font := get_theme_font("font")
		var font_size := get_theme_font_size("font_size")
		var wide := minf(font.get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size).x, size.x)
		var from := size.x - wide if alignment == HORIZONTAL_ALIGNMENT_RIGHT else 0.0
		var y := (size.y + font.get_ascent(font_size) - font.get_descent(font_size)) * 0.5 + UIStyle.scaled_px(2.0)
		draw_line(Vector2(from, y), Vector2(from + wide, y), get_theme_color("font_color"), maxf(1.0, UIStyle.scaled_px(1.0)))
