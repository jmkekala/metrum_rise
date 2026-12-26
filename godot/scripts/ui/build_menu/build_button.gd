# SPDX-License-Identifier: GPL-3.0-or-later

## A button of the build menu that draws itself in the menu's look. `text` stays its name, for the
## tooltip and for tests, but the engine's own drawing of it is off. A subclass gives its size in
## `measured()` and draws in `_draw`; both run again when the menu's theme changes.
extends Button

const Look = preload("res://scripts/ui/build_menu/build_look.gd")
const Tooltip = preload("res://scripts/ui/hud_tooltip.gd")

## Whether this is the picked one of its row.
var chosen := false:
	set(value):
		if chosen != value:
			chosen = value
			queue_redraw()

func _init() -> void:
	focus_mode = Control.FOCUS_NONE
	clip_text = true
	texture_filter = CanvasItem.TEXTURE_FILTER_LINEAR_WITH_MIPMAPS
	for state in ["normal", "hover", "pressed", "hover_pressed", "focus", "disabled"]:
		add_theme_stylebox_override(state, StyleBoxEmpty.new())
	for state in ["font_color", "font_hover_color", "font_pressed_color", "font_hover_pressed_color",
			"font_focus_color", "font_disabled_color"]:
		add_theme_color_override(state, Color.TRANSPARENT)
	add_theme_font_size_override("font_size", 1)

func _notification(what: int) -> void:
	if what == NOTIFICATION_THEME_CHANGED:
		remeasure()

## Takes the size again, after a change of what it shows.
func remeasure() -> void:
	custom_minimum_size = measured()
	queue_redraw()

## The size the button needs, in pixels.
func measured() -> Vector2:
	return Vector2.ZERO

## Shows the HUD's tooltip card on hover, with `detail` under the name and `key` as a keycap.
func explain(detail: String, key := "") -> void:
	tooltip_text = detail
	if not key.is_empty():
		set_meta(Tooltip.SHORTCUT_META, key)
	Tooltip.new().attach(self)

# The styled card stands in for the engine's tooltip.
func _get_tooltip(_at: Vector2) -> String:
	return ""
