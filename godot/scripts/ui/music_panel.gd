# SPDX-License-Identifier: GPL-3.0-or-later

## The music player's note icon and the card below it (`SOUND-03`, docs/sound.md "Music player").
##
## The icon sits in the gameplay menu bar and in the main menu's corner, and is hidden while there
## is no song. The card is built when it opens and freed when it closes, on `host`, so it hides
## with the scene's HUD: a new song shows it for a moment without its buttons, the pointer on the
## icon opens it whole until it leaves, and a click on the icon keeps it open until the next.
## `Music` (scripts/audio/music.gd) does the playing.
extends Button

const Look := preload("res://scripts/ui/build_menu/build_look.gd")
const HudIcons := preload("res://scripts/ui/hud_icons.gd")
const Tooltip := preload("res://scripts/ui/hud_tooltip.gd")
const UIStyle := preload("res://scripts/ui/ui_style.gd")
const SongList := preload("res://scripts/ui/song_list.gd")
const NOTE := preload("res://assets/ui/icons/music.svg")

const NEW_SONG_S := 5.0
const LEAVE_S := 0.4
const WIDTH := 262.0
const COVER_SIDE := 62.0
const BUTTON_SIDE := 34.0
const CARD_GAP := 6.0
const SCREEN_MARGIN := 12.0
# The height of the progress line that takes the pointer, and one turn of the wheel on it.
const LINE_REACH := 16.0
const KNOB_RADIUS := 5.0
const WHEEL_S := 10.0

enum Mode { CLOSED, NEW_SONG, OPEN }

var _host: Control
var _music: Node
var _mode := Mode.CLOSED
var _pinned := false
# Seconds until the card closes by itself; refreshed while the pointer is on it.
var _closes_in := 0.0
var _card: PanelContainer
var _elapsed: Label
var _line: ProgressBar
# The place in the song under a drag of the line, in seconds; negative without one.
var _dragged_to := -1.0
var _play_button: Button
# Whether the card shows the playlist; every opening starts without it.
var _listed := false
var _list: SongList
var _credits: AcceptDialog

## `host` covers the screen and carries the card; `side` is the icon's size.
func setup(host: Control, side: float) -> void:
	_host = host
	custom_minimum_size = Vector2.ONE * side
	size_flags_vertical = Control.SIZE_SHRINK_CENTER
	focus_mode = Control.FOCUS_NONE
	icon = NOTE
	expand_icon = true
	flat = true
	for state in ["normal", "hover", "pressed", "hover_pressed", "focus", "disabled"]:
		var ground := StyleBoxFlat.new()
		ground.bg_color = Look.DARK_HOVER if state.begins_with("hover") or state == "pressed" else Color.TRANSPARENT
		ground.set_content_margin_all(4)
		add_theme_stylebox_override(state, ground)

func _ready() -> void:
	set_process(false)
	_music = get_node_or_null("/root/Music")
	visible = false
	if _music == null:
		return
	_music.song_changed.connect(_on_song_changed)
	_music.state_changed.connect(_refresh)
	mouse_entered.connect(_open)
	pressed.connect(_on_pressed)
	_refresh()

func _refresh() -> void:
	visible = _music.available()
	var ink := Look.DARK_INK
	if _music.is_paused():
		ink.a = 0.45
	elif _mode != Mode.CLOSED:
		ink = UIStyle.HUD_ACCENT
	for state in ["icon_normal_color", "icon_hover_color", "icon_pressed_color", "icon_hover_pressed_color"]:
		add_theme_color_override(state, ink)
	if not visible:
		_close()
	elif _mode != Mode.CLOSED:
		_build_card()

func _on_song_changed() -> void:
	# Paused, a song is only taken up: there is nothing new to hear.
	if _mode == Mode.CLOSED and not _music.is_paused():
		_mode = Mode.NEW_SONG
		_closes_in = NEW_SONG_S
	_refresh()

func _open() -> void:
	_closes_in = LEAVE_S
	if _mode != Mode.OPEN:
		_mode = Mode.OPEN
		_refresh()

func _on_pressed() -> void:
	_pinned = not _pinned
	if _pinned:
		_open()
	else:
		_close()
		_refresh()

func _close() -> void:
	_mode = Mode.CLOSED
	_pinned = false
	_listed = false
	_free_card()

func _free_card() -> void:
	set_process(false)
	if is_instance_valid(_card):
		_card.queue_free()
	_card = null
	_list = null
	_dragged_to = -1.0

# Runs only while the card is up.
func _process(delta: float) -> void:
	var length: float = _music.length_s()
	var at: float = _dragged_to if _dragged_to >= 0.0 else _music.position_s()
	_line.value = at / length if length > 0.0 else 0.0
	if _elapsed != null:
		_elapsed.text = time_text(at)
	if _pinned or _dragged_to >= 0.0:
		return
	if _pointer_on(self) or _pointer_on(_card):
		if _mode == Mode.NEW_SONG and _pointer_on(_card):
			_open()
		_closes_in = maxf(_closes_in, LEAVE_S)
		return
	_closes_in -= delta
	if _closes_in <= 0.0:
		_close()
		_refresh()

# The card's rect reaches up to the icon, so the pointer may cross the gap between them.
func _pointer_on(control: Control) -> bool:
	return control.get_global_rect().grow_individual(0, CARD_GAP, 0, 0).has_point(control.get_global_mouse_position())

## "3:07".
static func time_text(seconds: float) -> String:
	var whole := int(seconds)
	return "%d:%02d" % [whole / 60, whole % 60]

func _build_card() -> void:
	# The list stays where it is under the pointer when a click on it brings the next song's card.
	var scroll := _list.scroll_vertical if is_instance_valid(_list) else -1
	_free_card()
	var whole := _mode == Mode.OPEN
	var song: Dictionary = _music.song()
	var column := VBoxContainer.new()
	column.custom_minimum_size.x = UIStyle.scaled_px(WIDTH)
	column.add_theme_constant_override("separation", int(UIStyle.scaled_px(10)))
	var head := HBoxContainer.new()
	head.add_theme_constant_override("separation", int(UIStyle.scaled_px(12)))
	column.add_child(head)
	head.add_child(_cover_box())
	var lines := VBoxContainer.new()
	lines.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	lines.alignment = BoxContainer.ALIGNMENT_CENTER
	lines.add_theme_constant_override("separation", 0)
	head.add_child(lines)
	_text(lines, song.title, 16, Color.WHITE)
	# The player's own file may name no artist and has no licence.
	if not song.artist.is_empty():
		_text(lines, song.artist, 14, Look.DARK_INK)
	if song.has("license"):
		if whole:
			lines.add_child(_licence_link(song.license))
		else:
			_text(lines, song.license, 12, Tooltip.DIM)
	column.add_child(_progress_row(whole))
	_play_button = null
	if whole:
		column.add_child(_button_row())
		if _listed:
			_list = _song_list(scroll)
			column.add_child(_list)

	_card = Tooltip.panel(column)
	_card.name = "MusicCard"
	_card.mouse_filter = Control.MOUSE_FILTER_STOP
	_card.resized.connect(_place)
	_host.add_child(_card)
	_place()
	set_process(true)

# Below the icon, its right edge inside the screen's.
func _place() -> void:
	if not is_instance_valid(_card):
		return
	var at := get_global_rect()
	var edge := _host.size.x - SCREEN_MARGIN
	_card.position = Vector2(edge - _card.size.x, at.end.y + CARD_GAP).round()

func _cover_box() -> Control:
	var box := Panel.new()
	box.custom_minimum_size = UIStyle.scaled_vector2(Vector2.ONE * COVER_SIDE)
	box.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	box.mouse_filter = Control.MOUSE_FILTER_IGNORE
	box.add_theme_stylebox_override("panel", UIStyle.panel_style(Look.DARK_CHOSEN, 0, Color.TRANSPARENT, 0))
	var cover: Texture2D = _music.cover()
	box.draw.connect(func():
		var rect := Rect2(Vector2.ZERO, box.size)
		if cover != null:
			Look.draw_covering(box, cover, rect)
		else:
			Look.draw_contained(box, NOTE, rect.grow(-box.size.x * 0.26), UIStyle.HUD_ACCENT))
	return box

func _text(parent: Control, text: String, size: int, ink: Color) -> Label:
	var label := Label.new()
	label.text = text
	label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	label.add_theme_color_override("font_color", ink)
	UIStyle.set_font_size(label, size)
	parent.add_child(label)
	return label

func _licence_link(licence: String) -> LinkButton:
	var link := LinkButton.new()
	link.name = "Licence"
	link.text = licence
	link.focus_mode = Control.FOCUS_NONE
	link.size_flags_horizontal = Control.SIZE_SHRINK_BEGIN
	link.add_theme_color_override("font_color", Tooltip.DIM)
	UIStyle.set_font_size(link, 12)
	link.pressed.connect(open_credits)
	return link

func _progress_row(whole: bool) -> Control:
	var row := HBoxContainer.new()
	row.add_theme_constant_override("separation", int(UIStyle.scaled_px(8)))
	_elapsed = _time(row, "0:00") if whole else null
	_line = ProgressBar.new()
	_line.show_percentage = false
	_line.max_value = 1.0
	_line.step = 0.0
	_line.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_line.add_theme_stylebox_override("background", UIStyle.panel_style(Look.DARK_CHOSEN, 0, Color.TRANSPARENT, 0))
	_line.add_theme_stylebox_override("fill", UIStyle.panel_style(UIStyle.HUD_ACCENT, 0, Color.TRANSPARENT, 0))
	var reach := Control.new()
	reach.name = "Line"
	reach.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	reach.custom_minimum_size.y = UIStyle.scaled_px(LINE_REACH)
	reach.mouse_filter = Control.MOUSE_FILTER_IGNORE
	reach.add_child(_line)
	_line.set_anchors_preset(Control.PRESET_HCENTER_WIDE)
	_line.offset_top = -UIStyle.scaled_px(1.5)
	_line.offset_bottom = UIStyle.scaled_px(1.5)
	row.add_child(reach)
	if whole:
		reach.mouse_filter = Control.MOUSE_FILTER_STOP
		reach.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
		reach.gui_input.connect(_on_line_input.bind(reach))
		# Not the member: a card on its way out draws once more after the next one is built.
		var line := _line
		line.draw.connect(func():
			line.draw_circle(Vector2(line.size.x * line.value, line.size.y * 0.5),
				UIStyle.scaled_px(KNOB_RADIUS), UIStyle.HUD_ACCENT, true, -1.0, true))
		_time(row, time_text(_music.length_s()))
	return row

# A click or drag on the line goes to that place in the song once the button is up; the wheel goes
# forward and back.
func _on_line_input(event: InputEvent, reach: Control) -> void:
	if event is InputEventMouseButton:
		match event.button_index:
			MOUSE_BUTTON_LEFT:
				if event.pressed:
					_dragged_to = _time_at(event.position.x, reach)
				elif _dragged_to >= 0.0:
					_music.seek(_dragged_to)
					_dragged_to = -1.0
			MOUSE_BUTTON_WHEEL_UP, MOUSE_BUTTON_WHEEL_DOWN:
				if event.pressed:
					var step := WHEEL_S if event.button_index == MOUSE_BUTTON_WHEEL_UP else -WHEEL_S
					_music.seek(_music.position_s() + step)
			_:
				return
	elif event is InputEventMouseMotion and _dragged_to >= 0.0:
		_dragged_to = _time_at(event.position.x, reach)
	else:
		return
	reach.accept_event()

func _time_at(x: float, reach: Control) -> float:
	return clampf(x / reach.size.x, 0.0, 1.0) * _music.length_s()

# As wide as its longest text, so the line does not move while the seconds count.
func _time(row: Control, text: String) -> Label:
	var label := _text(row, text, 12, Tooltip.DIM)
	label.text_overrun_behavior = TextServer.OVERRUN_NO_TRIMMING
	label.custom_minimum_size.x = UIStyle.scaled_px(28)
	label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	return label

# The playlist at the left end, previous, play and next in the middle, shuffle at the right end.
func _button_row() -> Control:
	var row := HBoxContainer.new()
	row.add_theme_constant_override("separation", int(UIStyle.scaled_px(10)))
	var playlist := _button(row, "playlist", "Playlist", _toggle_list)
	playlist.toggle_mode = true
	HudIcons.mark(playlist, _listed)
	row.add_child(_gap())
	_button(row, "previous", "Previous", _music.previous)
	_play_button = _button(row, "play" if _music.is_paused() else "pause",
		"Play" if _music.is_paused() else "Pause", _music.toggle_paused)
	_button(row, "next", "Next", _music.next)
	row.add_child(_gap())
	var shuffle := _button(row, "shuffle", "Shuffle", _music.toggle_shuffled)
	shuffle.toggle_mode = true
	HudIcons.mark(shuffle, _music.is_shuffled())
	return row

func _toggle_list() -> void:
	_listed = not _listed
	_build_card()

# Every song in the list's order with the one playing marked; a click plays that song.
func _song_list(scroll: int) -> SongList:
	var songs: Array[Dictionary] = _music.songs()
	var list := SongList.new()
	list.name = "Songs"
	list.setup(songs.size(), _music.song_index(), func(index: int) -> String: return _music.title_of(songs[index]), scroll)
	# The new song's card takes this one's place, so it runs once the press is over.
	list.picked.connect(func(index: int): _music.play_song.call_deferred(index))
	return list

func _gap() -> Control:
	var gap := Control.new()
	gap.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	gap.mouse_filter = Control.MOUSE_FILTER_IGNORE
	return gap

# The handler may build a new card in place of this one, so it runs once the press is over.
func _button(row: Control, icon_name: String, title: String, action: Callable) -> Button:
	var button := HudIcons.icon_button(icon_name, title, "", UIStyle.scaled_px(BUTTON_SIDE))
	button.name = title
	button.pressed.connect(func(): action.call_deferred())
	row.add_child(button)
	return button

## Every song's credit, with a button that copies them for a video's description.
func open_credits() -> void:
	if is_instance_valid(_credits):
		_credits.grab_focus()
		return
	_credits = AcceptDialog.new()
	_credits.title = "Music credits"
	_credits.ok_button_text = "Close"
	var copy := _credits.add_button("Copy credits", true)
	copy.name = "Copy"
	copy.pressed.connect(func():
		DisplayServer.clipboard_set(_music.credits_text())
		copy.text = "Copied")
	var scroll := ScrollContainer.new()
	scroll.custom_minimum_size = UIStyle.scaled_vector2(Vector2(600, 300))
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	_credits.add_child(scroll)
	var text := Label.new()
	text.name = "Text"
	text.text = _music.credits_text()
	text.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	text.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UIStyle.set_font_size(text, 13)
	scroll.add_child(text)
	_credits.confirmed.connect(_credits.queue_free)
	_credits.canceled.connect(_credits.queue_free)
	_host.add_child(_credits)
	_credits.popup_centered()
