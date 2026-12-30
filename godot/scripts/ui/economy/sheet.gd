# SPDX-License-Identifier: GPL-3.0-or-later

## The economy window's look (docs/ui.md "Economy Overview"): the cards' sheet and the bottom menu's
## bar as one theme, by day and by night, and the rows its pages are made of. The pages name what a
## label or a row is (a theme type variation), so a new theme recolours an open page in place.
extends RefCounted

const Card := preload("res://scripts/ui/building_card.gd")
const Look := preload("res://scripts/ui/build_menu/build_look.gd")
const UIStyle := preload("res://scripts/ui/ui_style.gd")

const PAD := 18.0
## The theme type that holds the colours the drawn controls ask for.
const COLOURS := &"Economy"
# By day and by night: own plants and adults, bought power and children, elders.
const CHART := {
	"a": [Color("2f62b5"), Color("5d8fd6")],
	"b": [Color("a87400"), Color("b98f1f")],
	"c": [Color("b0457a"), Color("cf6f98")],
}
# Each kind of label: its colour, size and font.
const LABELS := {
	"Key": ["ink", 16, Card.FontRegular],
	"Value": ["text", 16, Card.FontSemiBold],
	"Heading": ["text", 18, Card.FontBold],
	"Total": ["text", 16, Card.FontBold],
	"Big": ["text", 34, Card.FontBold],
	"Stat": ["text", 20, Card.FontBold],
	"Cap": ["ink", 15, Card.FontRegular],
	"SubValue": ["text", 15, Card.FontRegular],
	"ChosenKey": ["chosen_ink", 16, Card.FontRegular],
	"ChosenValue": ["chosen_ink", 16, Card.FontSemiBold],
	"WarnValue": ["warn_ink", 16, Card.FontSemiBold],
}


static func px(base: float) -> int:
	return maxi(1, roundi(UIStyle.scaled_px(base)))


static func theme(night: bool) -> Theme:
	var look := Card.look_for("utility", night)
	var menu: Dictionary = Look.NIGHT if night else Look.DAY
	var made := Theme.new()
	made.default_font = Card.FontRegular
	made.default_font_size = px(16)
	var colours := {
		"text": look["text"], "ink": look["ink"], "rule": look["rule"], "faint": look["rule"], "paper": look["bg"],
		"bad": menu["bad"], "hover": menu["hover"], "chosen": menu["chosen"], "chosen_ink": menu["chosen_ink"],
		"housing": menu["housing"], "commercial": menu["commercial"], "industrial": menu["industrial"],
		"warn_ink": UIStyle.SIGN_BLACK,
	}
	for key: String in CHART:
		colours[key] = CHART[key][1 if night else 0]
	for key: String in colours:
		made.set_color(key, COLOURS, colours[key])
	for kind: String in LABELS:
		made.set_type_variation(kind, "Label")
		made.set_color("font_color", kind, colours[LABELS[kind][0]])
		made.set_font_size("font_size", kind, px(LABELS[kind][1]))
		made.set_font("font", kind, LABELS[kind][2])
	var sheet := _band(look["bg"], 0.0, 0.0, 0.0)
	sheet.shadow_color = Color(0, 0, 0, 0.3)
	sheet.shadow_size = px(5)
	sheet.shadow_offset = Vector2(0, px(2))
	var bands := {
		"Sheet": sheet,
		"Plain": _band(Color.TRANSPARENT, PAD, 0.0, 0.0),
		"Head": _band(Color.TRANSPARENT, PAD, 13.0, 12.0),
		"RuledHead": _ruled(_band(Color.TRANSPARENT, PAD, 13.0, 12.0), look["rule"]),
		"Title": _band(Color.TRANSPARENT, PAD, 7.0, 6.0),
		"Row": _ruled(_band(Color.TRANSPARENT, PAD, 4.0, 4.0), look["rule"]),
		"Block": _ruled(_band(Color.TRANSPARENT, 0.0, 0.0, 0.0), look["rule"]),
		"Policy": _ruled(_band(Color.TRANSPARENT, PAD, 0.0, 0.0), look["rule"]),
		"PolicyHover": _ruled(_band(menu["hover"], PAD, 0.0, 0.0), look["rule"]),
		"PolicyChosen": _ruled(_band(menu["chosen"], PAD, 0.0, 0.0), look["rule"]),
		"Warn": _ruled(_band(UIStyle.SIGN_YELLOW, PAD, 6.0, 6.0), look["rule"]),
		"WarnRow": _ruled(_band(UIStyle.SIGN_YELLOW, PAD, 4.0, 4.0), look["rule"]),
	}
	var bar := _band(Look.DARK, 0.0, 0.0, 0.0)
	if night:
		bar.border_color = look["rule"]
		bar.border_width_bottom = px(1)
	bands["Bar"] = bar
	for kind: String in bands:
		made.set_type_variation(kind, "PanelContainer")
		made.set_stylebox("panel", kind, bands[kind])
	var line := StyleBoxLine.new()
	line.color = look["rule"]
	line.vertical = true
	line.thickness = px(1)
	made.set_stylebox("separator", "VSeparator", line)
	made.set_constant("separation", "VSeparator", px(1))
	_add_bar_buttons(made)
	_add_slider(made, "HSlider", look["text"], look["rule"])
	made.set_type_variation("ChosenSlider", "HSlider")
	_add_slider(made, "ChosenSlider", menu["chosen_ink"], Color(menu["chosen_ink"], 0.3))
	var track := StyleBoxEmpty.new()
	track.content_margin_left = px(3)
	track.content_margin_right = px(3)
	made.set_stylebox("scroll", "VScrollBar", track)
	for state in ["grabber", "grabber_highlight", "grabber_pressed"]:
		made.set_stylebox(state, "VScrollBar", _band(Color(menu["dim"], 0.55 if state == "grabber" else 0.9), 0.0, 0.0, 0.0))
	return made


static func _band(ground: Color, sides: float, above: float, below: float) -> StyleBoxFlat:
	var band := StyleBoxFlat.new()
	band.bg_color = ground
	band.content_margin_left = UIStyle.scaled_px(sides)
	band.content_margin_right = UIStyle.scaled_px(sides)
	band.content_margin_top = UIStyle.scaled_px(above)
	band.content_margin_bottom = UIStyle.scaled_px(below)
	return band


static func _ruled(band: StyleBoxFlat, rule: Color) -> StyleBoxFlat:
	band.border_color = rule
	band.border_width_top = px(1)
	return band


static func _add_bar_buttons(made: Theme) -> void:
	for kind in ["Tab", "BarClose"]:
		made.set_type_variation(kind, "Button")
		for state in ["normal", "hover", "pressed", "hover_pressed"]:
			var ground: Color = Look.DARK_CHOSEN if state.contains("pressed") else (Look.DARK_HOVER if state == "hover" else Color.TRANSPARENT)
			var box := _band(ground, 12.0, 8.0, 9.0)
			if kind == "Tab" and state.contains("pressed"):
				box.border_color = UIStyle.HUD_ACCENT
				box.border_width_bottom = px(3)
			made.set_stylebox(state, kind, box)
			made.set_color("font_color" if state == "normal" else "font_%s_color" % state, kind, Look.DARK_INK)
		made.set_stylebox("focus", kind, StyleBoxEmpty.new())
	made.set_font("font", "Tab", Card.FontSemiBold)
	made.set_font_size("font_size", "Tab", px(15))
	made.set_constant("icon_max_width", "Tab", px(36))
	made.set_constant("icon_max_width", "BarClose", px(16))
	made.set_constant("h_separation", "Tab", px(3))


static func _add_slider(made: Theme, kind: String, ink: Color, rest: Color) -> void:
	var track := _band(rest, 0.0, 1.5, 1.5)
	var filled := _band(ink, 0.0, 1.5, 1.5)
	made.set_stylebox("slider", kind, track)
	made.set_stylebox("grabber_area", kind, filled)
	made.set_stylebox("grabber_area_highlight", kind, filled)
	var knob := Image.create_empty(px(10), px(18), false, Image.FORMAT_RGBA8)
	knob.fill(ink)
	var picture := ImageTexture.create_from_image(knob)
	for state in ["grabber", "grabber_highlight", "grabber_disabled"]:
		made.set_icon(state, kind, picture)


static func label(text: String, kind: String) -> Label:
	var made := Label.new()
	made.text = text
	made.theme_type_variation = kind
	made.mouse_filter = Control.MOUSE_FILTER_IGNORE
	return made


## A full-width band of the page, of a kind of the theme, with `inside` in it.
static func band(parent: Control, kind: String, inside: Control) -> PanelContainer:
	var made := PanelContainer.new()
	made.theme_type_variation = kind
	made.mouse_filter = Control.MOUSE_FILTER_PASS
	inside.mouse_filter = Control.MOUSE_FILTER_IGNORE
	made.add_child(inside)
	parent.add_child(made)
	return made


static func across(gap := 0.0) -> HBoxContainer:
	var made := HBoxContainer.new()
	made.mouse_filter = Control.MOUSE_FILTER_IGNORE
	made.add_theme_constant_override("separation", roundi(UIStyle.scaled_px(gap)))
	return made


static func down(gap := 0.0) -> VBoxContainer:
	var made := VBoxContainer.new()
	made.mouse_filter = Control.MOUSE_FILTER_IGNORE
	made.add_theme_constant_override("separation", roundi(UIStyle.scaled_px(gap)))
	return made


## A name and a value at the two ends of a band; returns the value's label.
static func row(parent: Control, title: String, kind := "Row", key := "Key", value := "Value") -> Label:
	var line := across(12.0)
	var name := label(title, key)
	name.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	line.add_child(name)
	var number := label("", value)
	line.add_child(number)
	band(parent, kind, line)
	return number


static func heading(parent: Control, title: String, value := "Heading") -> Label:
	return row(parent, title, "Title", "Heading", value)


## A large figure over what it is; returns its labels.
static func figure(parent: Control, kind: String) -> Array[Label]:
	var box := down()
	box.size_flags_vertical = Control.SIZE_SHRINK_END
	var number := label("", kind)
	var cap := label("", "Cap")
	box.add_child(number)
	box.add_child(cap)
	parent.add_child(box)
	return [number, cap]


## Two columns of the same width with a rule between them and, where `ruled`, one above.
static func columns(parent: Control, ruled := true) -> Array[VBoxContainer]:
	var both := across()
	var sides: Array[VBoxContainer] = [down(), down()]
	for side in sides:
		side.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		side.custom_minimum_size.x = UIStyle.scaled_px(400.0)
	both.add_child(sides[0])
	both.add_child(VSeparator.new())
	both.add_child(sides[1])
	band(parent, "Block" if ruled else "Plain", both)
	if not ruled:
		both.get_parent().add_theme_stylebox_override("panel", StyleBoxEmpty.new())
	return sides


static func slider(low: float, high: float, step: float) -> HSlider:
	var made := HSlider.new()
	made.min_value = low
	made.max_value = high
	made.step = step
	made.scrollable = false
	made.focus_mode = Control.FOCUS_NONE
	made.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	made.custom_minimum_size.y = UIStyle.scaled_px(20.0)
	made.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	made.drag_started.connect(func() -> void: made.set_meta(&"held", true))
	made.drag_ended.connect(func(_changed: bool) -> void: made.remove_meta(&"held"))
	return made


## Follows the game's value unless the player holds the slider.
static func follow(made: HSlider, value: float) -> void:
	if not made.has_meta(&"held"):
		made.set_value_no_signal(value)


static func money(value: float) -> String:
	var whole := roundi(value)
	return ("−" if whole < 0 else "") + "$" + UIStyle.thousands(absi(whole))


static func signed_money(value: float) -> String:
	return ("+" if roundi(value) > 0 else "") + money(value)


static func signed_count(value: int) -> String:
	return ("+" if value > 0 else "−" if value < 0 else "") + UIStyle.thousands(absi(value))


## Money on an axis: "$25k".
static func short_money(value: float) -> String:
	var amount := absf(value)
	var sign := "−" if value < 0.0 else ""
	for unit: Array in [[1e9, "bn"], [1e6, "M"], [1e3, "k"]]:
		if amount >= unit[0]:
			return "%s$%s%s" % [sign, String.num(amount / unit[0], 1).trim_suffix(".0"), unit[1]]
	return "%s$%s" % [sign, String.num(amount, 1).trim_suffix(".0")]


## Energy on an axis: "6 MWh".
static func short_energy(kwh: float) -> String:
	return String.num(kwh / 1000.0, 2).trim_suffix(".0") + " MWh" if kwh >= 1000.0 else String.num(kwh, 1).trim_suffix(".0") + " kWh"


static func amount(value: float, unit: String) -> String:
	return UIStyle.thousands(roundi(value)) + " " + unit


static func sum(entries: Array, field: String) -> float:
	var total := 0.0
	for entry: Dictionary in entries:
		total += float(entry.get(field, 0.0))
	return total


static func series(entries: Array, field: String) -> PackedFloat64Array:
	var values := PackedFloat64Array()
	for entry: Dictionary in entries:
		values.append(float(entry.get(field, 0.0)))
	return values


static func days_of(entries: Array) -> PackedInt64Array:
	var days := PackedInt64Array()
	for entry: Dictionary in entries:
		days.append(int(entry.get("day_index", 0)))
	return days
