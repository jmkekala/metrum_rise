# SPDX-License-Identifier: GPL-3.0-or-later

## The music card's playlist (`SOUND-03`): one row a song with its artist, the one playing marked, a click picks one.
##
## It draws the rows in view only. ItemList lays out every row each time the card is built anew,
## a third of a second for the 20,000 songs that a player's own folder may hold.
extends ScrollContainer

const Look := preload("res://scripts/ui/build_menu/build_look.gd")
const Tooltip := preload("res://scripts/ui/hud_tooltip.gd")
const UIStyle := preload("res://scripts/ui/ui_style.gd")

const ROWS_SHOWN := 8
const ROW_HEIGHT := 22.0
const FONT_SIZE := 13
const INDENT := 6.0
const ARTIST_SHARE := 0.45

signal picked(index: int)

var count := 0
var current := -1

var _names: Callable
var _rows := Control.new()
var _hovered := -1

## `names` gives `title` and `artist` of the song at an index of the `songs` songs; `playing` is marked.
## The list starts scrolled to `scroll`, an earlier list's, unless that leaves the song playing out
## of view; it then shows that song with a few before it.
func setup(songs: int, playing: int, names: Callable, scroll: int) -> void:
	count = songs
	current = playing
	_names = names
	horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	custom_minimum_size.y = _row_height() * mini(count, ROWS_SHOWN)
	add_theme_stylebox_override("panel", UIStyle.panel_style(Look.DARK_CHOSEN, 0, Color.TRANSPARENT, 0))
	_rows.custom_minimum_size.y = _row_height() * count
	_rows.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_rows.mouse_filter = Control.MOUSE_FILTER_PASS
	_rows.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	_rows.draw.connect(_draw_rows)
	_rows.gui_input.connect(_on_input)
	_rows.mouse_exited.connect(_hover.bind(-1))
	add_child(_rows)
	get_v_scroll_bar().value_changed.connect(func(_value: float): _rows.queue_redraw())
	var row := _row_height() * maxi(current, 0)
	if scroll < 0 or row < scroll or row + _row_height() > scroll + custom_minimum_size.y:
		scroll = int(_row_height() * maxi(current - ROWS_SHOWN / 2 + 1, 0))
	# The bar learns its range at the first layout, too late for the first frame.
	get_v_scroll_bar().max_value = _rows.custom_minimum_size.y
	scroll_vertical = scroll

## Draws the rows again after `names` has changed.
func refresh() -> void:
	_rows.queue_redraw()

## Where the row of the song `index` is on the screen.
func row_rect(index: int) -> Rect2:
	var height := _row_height()
	return Rect2(_rows.global_position + Vector2(0, height * index), Vector2(_rows.size.x, height))

func _row_height() -> float:
	return roundf(UIStyle.scaled_px(ROW_HEIGHT))

func _draw_rows() -> void:
	var height := _row_height()
	var font := get_theme_font("font", "Label")
	var font_size := UIStyle.scaled_font_size(FONT_SIZE)
	var indent := UIStyle.scaled_px(INDENT)
	var first := maxi(int(scroll_vertical / height), 0)
	for index in range(first, mini(first + ROWS_SHOWN + 2, count)):
		var row := Rect2(0, height * index, _rows.size.x, height)
		if index == current or index == _hovered:
			_rows.draw_rect(row, Look.DARK_HOVER)
		var song: Dictionary = _names.call(index)
		var room := row.size.x - indent * 2.0
		# The artist at the right end, in at most the share that leaves the title readable.
		if not song.artist.is_empty():
			var artist := _line(song.artist, font, font_size)
			var width := minf(ceilf(artist.get_line_width()), room * ARTIST_SHARE)
			_draw_line(artist, row, row.size.x - indent - width, width, Tooltip.DIM)
			room -= width + indent
		_draw_line(_line(song.title, font, font_size), row, indent, room,
			UIStyle.HUD_ACCENT if index == current else Look.DARK_INK)

func _line(text: String, font: Font, font_size: int) -> TextLine:
	var line := TextLine.new()
	line.add_string(text, font, font_size)
	line.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	return line

func _draw_line(line: TextLine, row: Rect2, x: float, width: float, ink: Color) -> void:
	line.width = width
	line.draw(_rows.get_canvas_item(), row.position + Vector2(x, (row.size.y - line.get_size().y) * 0.5), ink)

func _on_input(event: InputEvent) -> void:
	if event is InputEventMouseMotion:
		_hover(_index_at(event.position.y))
	elif event is InputEventMouseButton and event.pressed and event.button_index == MOUSE_BUTTON_LEFT:
		var index := _index_at(event.position.y)
		if index >= 0:
			picked.emit(index)
		_rows.accept_event()

func _index_at(y: float) -> int:
	var index := int(y / _row_height())
	return index if index >= 0 and index < count else -1

func _hover(index: int) -> void:
	if index != _hovered:
		_hovered = index
		_rows.queue_redraw()
