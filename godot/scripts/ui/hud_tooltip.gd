# SPDX-License-Identifier: GPL-3.0-or-later

## Event-driven HUD tooltip. Reads the owner's text and tooltip_text when shown, so library
## edits and selection changes need no second copy of the content. Never takes mouse focus. The card has
## the build menu bar's dark ground and type, by day and night, for it opens beside dark bars.
extends Node

const UIStyle = preload("res://scripts/ui/ui_style.gd")
const Look = preload("res://scripts/ui/build_menu/build_look.gd")

## The card's quieter text.
const DIM: Color = Look.NIGHT["dim"]
const DELAY := 0.15
## Control meta holding the shortcut key drawn as a keycap; see HudIcons.set_shortcut.
const SHORTCUT_META := &"hud_shortcut"
## Control meta holding a Callable that builds the card's whole content (a Control), in place of
## the title and body, e.g. the road tiles' `RoadTypeCard`.
const CARD_META := &"hud_tooltip_card"

var _button: Control
var _title := ""
var _timer: Timer
var _layer: CanvasLayer
var _card: PanelContainer
# The button's rect the open card was placed against.
var _anchor := Rect2()

## Installs one delayed tooltip on a HUD button; the button suppresses its native tooltip.
func attach(button: Control, title: String = "") -> void:
	_button = button
	_title = title
	button.add_child(self)
	_timer = Timer.new()
	_timer.one_shot = true
	_timer.wait_time = DELAY
	add_child(_timer)
	_timer.timeout.connect(_show)
	button.mouse_entered.connect(func(): _timer.start())
	button.mouse_exited.connect(_hide)
	if button is BaseButton:
		button.button_down.connect(_hide)
	button.visibility_changed.connect(_hide)
	button.resized.connect(_hide)
	set_process(false)

# While a card is open, a button that moves without resizing takes its card along.
func _process(_delta: float) -> void:
	if is_instance_valid(_card) and _button.get_global_rect() != _anchor:
		_place()

func _show() -> void:
	if not _button.is_visible_in_tree() or not _hovered():
		return
	_open()

func _hovered() -> bool:
	return _button.get_global_rect().has_point(_button.get_global_mouse_position())

func _open() -> void:
	_layer = CanvasLayer.new()
	_layer.layer = 100
	add_child(_layer)
	var viewport_size := _button.get_viewport_rect().size
	var width := minf(UIStyle.scaled_px(310), viewport_size.x - 60)
	if _button.has_meta(CARD_META):
		_card = panel(_button.get_meta(CARD_META).call())
	else:
		var title: String = _button.text if _button is Button else _title
		var body := _button.tooltip_text
		_card = view(title, body, width, str(_button.get_meta(SHORTCUT_META, "")))
	_card.visible = false
	_card.resized.connect(_place, CONNECT_DEFERRED)
	_layer.add_child(_card)
	_place.call_deferred()

func _place() -> void:
	if not is_instance_valid(_card):
		return
	_card.reset_size()
	var bounds := _button.get_viewport_rect()
	var anchor := _button.get_global_rect()
	_anchor = anchor
	var at := Vector2(
		anchor.get_center().x - _card.size.x * 0.5, anchor.position.y - _card.size.y - 12)
	if at.y < 12:
		at.y = anchor.end.y + 12
	at.x = clampf(at.x, 12, maxf(12, bounds.size.x - _card.size.x - 12))
	at.y = clampf(at.y, 12, maxf(12, bounds.size.y - _card.size.y - 12))
	_card.position = at.round()
	_card.show()
	set_process(true)

func _hide() -> void:
	_timer.stop()
	if is_instance_valid(_layer):
		_layer.hide()
		_layer.queue_free()
	_layer = null
	_card = null
	set_process(false)

## The card's shell around `content`: a plain dark sheet with the menu's type.
static func panel(content: Control) -> PanelContainer:
	var shell := PanelContainer.new()
	shell.mouse_filter = Control.MOUSE_FILTER_IGNORE
	var type := Theme.new()
	type.default_font = Look.FontSemiBold
	shell.theme = type
	var style := UIStyle.panel_style(Look.DARK, 0, Color.TRANSPARENT, 0)
	style.shadow_color = Color(0, 0, 0, 0.3)
	style.shadow_size = int(UIStyle.scaled_px(4))
	style.shadow_offset = Vector2(0, UIStyle.scaled_px(2))
	_pad(style, 14, 11)
	shell.add_theme_stylebox_override("panel", style)
	shell.add_child(content)
	return shell

## Builds a wrapped, scale-aware card: a name alone is a compact label.
static func view(title: String, body: String, width: float, key: String = "") -> PanelContainer:
	var column := VBoxContainer.new()
	column.mouse_filter = Control.MOUSE_FILTER_IGNORE
	column.add_theme_constant_override("separation", int(UIStyle.scaled_px(5)))
	var card := panel(column)
	var lines := body.split("\n", false)
	if lines.is_empty():
		_pad(card.get_theme_stylebox("panel") as StyleBoxFlat, 10, 5)
	else:
		column.custom_minimum_size.x = width
	column.add_child(heading(title, key, 14 if lines.is_empty() else 16))
	for line in lines:
		text(column, line, 14, DIM).add_theme_font_override("font", Look.FontRegular)
	return card

## The card's first row: the name, and the shortcut at the right end.
static func heading(title: String, key: String, font_size: int = 16) -> HBoxContainer:
	var row := HBoxContainer.new()
	row.mouse_filter = Control.MOUSE_FILTER_IGNORE
	row.add_theme_constant_override("separation", int(UIStyle.scaled_px(10)))
	var name_label := text(row, title, font_size, Look.DARK_INK)
	name_label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	if font_size < 16:
		name_label.autowrap_mode = TextServer.AUTOWRAP_OFF
	if not key.is_empty():
		row.add_child(_keycap(key))
	return row

## A wrapping line of the card, added to `parent`.
static func text(parent: Control, words: String, font_size: int, color: Color) -> Label:
	var label := Label.new()
	label.text = words
	label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	UIStyle.set_font_size(label, font_size)
	label.add_theme_color_override("font_color", color)
	parent.add_child(label)
	return label

static func _pad(style: StyleBoxFlat, sides: float, ends: float) -> void:
	for side in [SIDE_LEFT, SIDE_RIGHT]:
		style.set_content_margin(side, UIStyle.scaled_px(sides))
	for side in [SIDE_TOP, SIDE_BOTTOM]:
		style.set_content_margin(side, UIStyle.scaled_px(ends))

# The shortcut as the menu's bar draws it: dark on a light block.
static func _keycap(key: String) -> PanelContainer:
	var cap := PanelContainer.new()
	cap.mouse_filter = Control.MOUSE_FILTER_IGNORE
	cap.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	var style := UIStyle.panel_style(Look.DARK_INK, 0, Color.TRANSPARENT, 0)
	_pad(style, 5, 0)
	cap.add_theme_stylebox_override("panel", style)
	text(cap, key, 12, Look.DARK_CHOSEN).autowrap_mode = TextServer.AUTOWRAP_OFF
	return cap
