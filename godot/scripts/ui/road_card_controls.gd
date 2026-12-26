# SPDX-License-Identifier: GPL-3.0-or-later

## Rows and switches for the road sheet. Recolour in place to keep focus and pending edits.
extends RefCounted

const Card = preload("res://scripts/ui/building_card.gd")
const UIStyle = preload("res://scripts/ui/ui_style.gd")

var _labels: Array[Label] = []
var _rules: Array[StyleBoxFlat] = []
var _buttons: Array[Button] = []
var _switches: Array[Switch] = []

class Switch extends Button:
	var ink: Color
	var paper: Color

	func _draw() -> void:
		var s := size.x / 38.0
		var frame := StyleBoxFlat.new()
		frame.set_corner_radius_all(roundi(3 * s))
		frame.set_border_width_all(maxi(1, roundi(1.5 * s)))
		frame.border_color = ink
		frame.bg_color = ink if button_pressed else paper
		if is_hovered() and not disabled:
			frame.bg_color = frame.bg_color.lerp(paper if button_pressed else ink, 0.16)
		draw_style_box(frame, Rect2(Vector2.ZERO, size))
		draw_rect(Rect2(Vector2(20.5 if button_pressed else 3.5, 3.5) * s, Vector2(14, 13) * s),
			paper if button_pressed else ink)

func toggle() -> Button:
	var button := Switch.new()
	button.custom_minimum_size = UIStyle.scaled_vector2(Vector2(38, 20))
	button.toggle_mode = true
	button.focus_mode = Control.FOCUS_NONE
	button.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	for state in ["normal", "hover", "pressed", "hover_pressed", "disabled"]:
		button.add_theme_stylebox_override(state, StyleBoxEmpty.new())
	_switches.append(button)
	return button

func label(text: String, value := false) -> Label:
	var made := Label.new()
	made.text = text
	style_label(made, value)
	return made

func style_label(made: Label, value: bool) -> void:
	made.set_meta("value", value)
	made.add_theme_font_override("font", Card.FontSemiBold if value else Card.FontRegular)
	UIStyle.set_font_size(made, 15 if value else 14)
	made.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_labels.append(made)

func row(parent: Control, height: int, ruled := true, above := 0, below := 0) -> HBoxContainer:
	var box := HBoxContainer.new()
	box.custom_minimum_size.y = UIStyle.scaled_px(height)
	box.add_theme_constant_override("separation", 0)
	var band := StyleBoxFlat.new()
	band.bg_color = Color.TRANSPARENT
	band.content_margin_left = UIStyle.scaled_px(Card.PAD)
	band.content_margin_right = band.content_margin_left
	band.content_margin_top = UIStyle.scaled_px(above)
	band.content_margin_bottom = UIStyle.scaled_px(below)
	if ruled:
		band.border_width_top = maxi(1, int(UIStyle.scaled_px(1)))
		_rules.append(band)
	var panel := PanelContainer.new()
	panel.add_theme_stylebox_override("panel", band)
	panel.add_child(box)
	parent.add_child(panel)
	return box

func sides(parent: Control, title: String, controls: Array, first := false) -> Control:
	var box := row(parent, 36, not first)
	box.add_child(controls[0])
	var key := label(title)
	key.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	key.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	box.add_child(key)
	box.add_child(controls[1])
	for child: Control in box.get_children():
		child.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	return box.get_parent()

func setting(parent: Control, title: String, control: Control, height := 40) -> Control:
	var box := row(parent, height)
	var key := label(title)
	key.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	box.add_child(key)
	control.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	box.add_child(control)
	return box.get_parent()

func segments(parent: Control, titles: Array, pressed: Callable) -> Array[Button]:
	var group := HBoxContainer.new()
	group.add_theme_constant_override("separation", 0)
	var buttons: Array[Button] = []
	for i in titles.size():
		var part := button(titles[i], 14)
		part.set_meta("segment", i)
		part.toggle_mode = true
		part.custom_minimum_size = UIStyle.scaled_vector2(Vector2([54, 61, 64][i], 26))
		part.pressed.connect(pressed.bind(i))
		group.add_child(part)
		buttons.append(part)
	setting(parent, "Built as", group)
	return buttons

func button(title: String, font_size := 15) -> Button:
	var made := Button.new()
	made.text = title
	made.custom_minimum_size.y = UIStyle.scaled_px(30)
	style_button(made, font_size)
	return made

func style_button(made: Button, font_size: int) -> void:
	made.focus_mode = Control.FOCUS_NONE
	made.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	made.add_theme_font_override("font", Card.FontSemiBold)
	UIStyle.set_font_size(made, font_size)
	_buttons.append(made)

func set_look(look: Dictionary) -> void:
	for band in _rules:
		band.border_color = look.rule
	for made in _labels:
		made.add_theme_color_override("font_color", look.text if made.get_meta("value") else look.ink)
	for button in _switches:
		button.ink = look.text
		button.paper = look.bg
		button.queue_redraw()
	for made in _buttons:
		_style(made, look)

func _style(made: Button, look: Dictionary) -> void:
	var segment := int(made.get_meta("segment", -1))
	var line := Color(look.rule, 0.4)
	var radius := int(UIStyle.scaled_px(3))
	for state: String in ["normal", "hover", "pressed", "hover_pressed", "disabled"]:
		var filled := made.has_meta("primary") or state.contains("pressed")
		var style := StyleBoxFlat.new()
		style.set_content_margin_all(0)
		style.set_border_width_all(maxi(1, int(UIStyle.scaled_px(1))))
		if segment > 0:
			style.border_width_left = 0
		if segment <= 0:
			style.corner_radius_top_left = radius
			style.corner_radius_bottom_left = radius
		if segment == -1 or segment == 2:
			style.corner_radius_top_right = radius
			style.corner_radius_bottom_right = radius
		style.border_color = look.text if filled else line
		style.bg_color = look.text if filled else Color.TRANSPARENT
		if state.begins_with("hover"):
			style.bg_color = look.text.lerp(look.bg, 0.14) if filled else look.rule
		var ink: Color = look.bg if filled else look.text
		if state == "disabled":
			style.border_color.a *= 0.4
			style.bg_color.a *= 0.4
			if not filled:
				ink.a *= 0.4
		made.add_theme_stylebox_override(state, style)
		made.add_theme_color_override("font_color" if state == "normal" else "font_%s_color" % state, ink)
