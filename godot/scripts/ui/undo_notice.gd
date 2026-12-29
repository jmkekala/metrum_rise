# SPDX-License-Identifier: GPL-3.0-or-later

## The word when Ctrl+Z or Ctrl+Shift+Z is refused (round X1, `docs/parcels.md` 19.27): the input
## manager calls `watch` after queuing an undo or a redo; until the simulation thread answers, the
## notice reads the answer once a frame (`take_undo_answer`, which never takes the core), then stops.
## A refusal's line, worded in Rust, shows for `HOLD_S` in small letters by the pointer, or low on the
## screen while the mouse steers a view; a done undo, or nothing to undo, shows nothing. Other answers
## to what the player just did use it too (`show_line`). A view only: Rust decides whether and why.
##
## Rust methods called: take_undo_answer()
extends CanvasLayer

const UIStyle = preload("res://scripts/ui/ui_style.gd")
## Seconds a refusal stays on the screen.
const HOLD_S := 4.0
const FROM_POINTER := Vector2(18.0, 20.0)
const FROM_EDGE := 90.0

var simulation_node: Node
## Refusals shown since the start, and the last one's line: for tests.
var shown_count := 0
var last_text := ""

var _notice := PanelContainer.new()
var _label := Label.new()
var _hold := Timer.new()

func _ready() -> void:
	_notice.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_notice.add_theme_stylebox_override("panel", _ground())
	_notice.hide()
	_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_label.add_theme_color_override("font_color", UIStyle.TEXT_PRIMARY)
	_notice.add_child(_label)
	add_child(_notice)
	_hold.one_shot = true
	_hold.timeout.connect(_notice.hide)
	add_child(_hold)
	set_process(false)

## Reads the answer of the undo or redo just queued, a frame at a time until it comes.
func watch() -> void:
	set_process(simulation_node != null)

func _process(_delta: float) -> void:
	var answer: Dictionary = simulation_node.take_undo_answer()
	if bool(answer.get("pending", false)):
		return
	set_process(false)
	if bool(answer.get("refused", false)):
		show_line(str(answer.get("reason", "")))

## Shows one line for `HOLD_S`: a refusal's, or what a load left out of its save.
func show_line(line: String) -> void:
	last_text = line
	shown_count += 1
	_label.text = line
	_notice.show()
	_place()
	_hold.start(HOLD_S)

## The line shown now, empty when none.
func text() -> String:
	return _label.text if _notice.visible else ""

# Beside the pointer, inside the screen; low in the middle while the mouse has none.
func _place() -> void:
	UIStyle.set_font_size(_label, 15)
	_notice.reset_size()
	var screen := get_viewport().get_visible_rect().size
	var at := get_viewport().get_mouse_position() + FROM_POINTER * UIStyle.ui_scale()
	if Input.mouse_mode == Input.MOUSE_MODE_CAPTURED:
		at = Vector2((screen.x - _notice.size.x) * 0.5, screen.y - FROM_EDGE * UIStyle.ui_scale() - _notice.size.y)
	_notice.position = at.clamp(Vector2.ZERO, (screen - _notice.size).max(Vector2.ZERO)).round()

func _ground() -> StyleBoxFlat:
	var ground := UIStyle.panel_style(Color(0.10, 0.11, 0.13, 0.92), 6, Color.TRANSPARENT, 0)
	ground.set_content_margin_all(UIStyle.scaled_px(8.0))
	return ground
