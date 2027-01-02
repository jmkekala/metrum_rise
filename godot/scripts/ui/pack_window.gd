# SPDX-License-Identifier: GPL-3.0-or-later

## The download window (`TOOLS-85`), drawn like Options over a dimmed screen: every pack the game
## offers as a tick with its size, then a progress bar, and what went wrong or was installed. The
## main menu opens it while a listed pack is missing or older; Options > Mods opens the same one,
## with the packs the player declined. pack_download.gd does the work. Takes the keyboard while
## open; Esc closes it, but never ends a download.
extends CanvasLayer

const OptionsRows = preload("res://scripts/ui/options_rows.gd")
const PackDownload = preload("res://scripts/ui/pack_download.gd")
const UIStyle = preload("res://scripts/ui/ui_style.gd")

const COLUMN_WIDTH := 620.0

## The window went away, whatever was installed.
signal closed
# The player's answer to the question about their changed copy.
signal _answered(replace: bool)

var download: PackDownload
# Opened by the main menu: `Not now` and an unticked pack are remembered.
var _from_menu := false
var _offers: Array = []
# Pack id -> its tick.
var _ticks: Dictionary = {}
# The packs still to fetch, and the titles of those installed.
var _queue: Array = []
var _installed := PackedStringArray()
# Bytes of this run: of the finished packs, and of all.
var _done_bytes := 0
var _total_bytes := 0
var _text: Label
var _list: VBoxContainer
var _bar: ProgressBar
var _secondary: Button
var _primary: Button
# What the two buttons do now; an invalid one is hidden.
var _on_secondary := Callable()
var _on_primary := Callable()
# What Esc does now.
var _on_escape := Callable()

## Opens the window over the main menu when there is a pack to offer that the player has not
## declined; returns it, or null.
static func offer(menu: Node):
	var work := PackDownload.new(menu)
	if work.offers(false).is_empty():
		return null
	return open(menu, work, true)

## Opens the window under `parent` for `work`, whose host it becomes.
static func open(parent: Node, work: PackDownload, from_menu: bool):
	var window = load("res://scripts/ui/pack_window.gd").new()
	window.name = "PackWindow"
	window.download = work
	window._from_menu = from_menu
	work.host = window
	parent.add_child(window)
	return window

func _ready() -> void:
	# Above Options.
	layer = 121
	_build_ui()
	if _from_menu:
		OptionsRows.fade_covered(get_tree(), 0.0)
	_choose()

# Also when the game quits: a download under way leaves nothing behind.
func _exit_tree() -> void:
	download.cancel()

func _process(_delta: float) -> void:
	var job = download.job
	if job == null or job.cancelled or _queue.is_empty():
		return
	var title: String = _queue[0].title
	_bar.value = _done_bytes + job.received
	if job.unpacking:
		_text.text = "Checking and unpacking %s…" % title
	else:
		_text.text = "Downloading %s…\n%s of %s" % [title, String.humanize_size(job.received), String.humanize_size(job.bytes)]

func _input(event: InputEvent) -> void:
	if UIStyle.is_mouse_back(event):
		_escape()
		get_viewport().set_input_as_handled()
	elif event is InputEventKey:
		if event.pressed and not event.echo:
			if event.keycode == KEY_ESCAPE:
				_escape()
			elif event.keycode in [KEY_ENTER, KEY_KP_ENTER] and _primary.visible and not _primary.disabled:
				_on_primary.call()
		# Nothing behind the window reacts to keys while it is open.
		if is_inside_tree():
			get_viewport().set_input_as_handled()

func _escape() -> void:
	if _on_escape.is_valid():
		_on_escape.call()

func _build_ui() -> void:
	var backdrop := ColorRect.new()
	backdrop.color = Color(0.02, 0.03, 0.04, 0.97)
	backdrop.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	backdrop.mouse_filter = Control.MOUSE_FILTER_STOP
	add_child(backdrop)
	var center := CenterContainer.new()
	center.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	backdrop.add_child(center)
	var column := VBoxContainer.new()
	var screen := get_viewport().get_visible_rect().size
	column.custom_minimum_size.x = minf(UIStyle.scaled_px(COLUMN_WIDTH), screen.x * 0.92)
	column.add_theme_constant_override("separation", int(UIStyle.scaled_px(12)))
	center.add_child(column)

	var title := Label.new()
	title.text = "DOWNLOAD PACKS"
	UIStyle.set_font_size(title, 30)
	title.add_theme_color_override("font_color", UIStyle.TEXT_PRIMARY)
	column.add_child(title)
	_text = Label.new()
	_text.name = "Text"
	_text.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	UIStyle.set_font_size(_text, 15)
	_text.add_theme_color_override("font_color", UIStyle.TEXT_DIM)
	column.add_child(_text)
	column.add_child(OptionsRows.hairline())
	_list = VBoxContainer.new()
	_list.add_theme_constant_override("separation", 0)
	column.add_child(_list)
	_bar = ProgressBar.new()
	_bar.show_percentage = false
	_bar.custom_minimum_size.y = UIStyle.scaled_px(6)
	_bar.add_theme_stylebox_override("background", UIStyle.panel_style(Color(1, 1, 1, 0.14), 3, Color.TRANSPARENT, 0))
	_bar.add_theme_stylebox_override("fill", UIStyle.panel_style(UIStyle.HUD_ACCENT, 3, Color.TRANSPARENT, 0))
	column.add_child(_bar)

	var footer := HBoxContainer.new()
	footer.alignment = BoxContainer.ALIGNMENT_END
	footer.add_theme_constant_override("separation", int(UIStyle.scaled_px(24)))
	column.add_child(footer)
	_secondary = _footer_button(footer, "Secondary", func(): _on_secondary.call())
	_primary = _footer_button(footer, "Primary", func(): _on_primary.call())
	_primary.add_theme_color_override("font_color", UIStyle.HUD_ACCENT)
	_primary.add_theme_color_override("font_hover_color", UIStyle.HUD_ACCENT.lightened(0.4))

func _footer_button(footer: HBoxContainer, node_name: String, action: Callable) -> Button:
	var button := UIStyle.menu_text_button("", 15, false)
	button.name = node_name
	button.custom_minimum_size.y = UIStyle.scaled_px(48)
	button.pressed.connect(action)
	footer.add_child(button)
	return button

# One state of the window: its text, whether the list or the bar shows, and its two buttons. An
# empty label hides its button.
func _show(text: String, shown: Control, secondary: String, on_secondary: Callable, primary: String, on_primary: Callable) -> void:
	_text.text = text
	_list.visible = shown == _list
	_bar.visible = shown == _bar
	_secondary.text = secondary.to_upper()
	_secondary.visible = not secondary.is_empty()
	_on_secondary = on_secondary
	_primary.text = primary.to_upper()
	_primary.visible = not primary.is_empty()
	_primary.disabled = false
	_on_primary = on_primary
	_on_escape = Callable()

# The packs to pick from, all ticked.
func _choose() -> void:
	_offers = download.offers(not _from_menu)
	if _offers.is_empty():
		_close()
		return
	for child in _list.get_children():
		child.queue_free()
	_ticks.clear()
	for entry: Dictionary in _offers:
		_add_row(entry)
	_show("These packs do not come with the game itself. Choose what to download; the game checks and installs it."
			+ (" You can also do this later in Options > Mods." if _from_menu else ""),
		_list, "Not now" if _from_menu else "Close", _not_now if _from_menu else _close, "Download", _start)
	# Esc puts the question off; only `Not now` is an answer.
	_on_escape = _close
	_sync_total()

func _add_row(entry: Dictionary) -> void:
	var line := HBoxContainer.new()
	line.add_theme_constant_override("separation", 12)
	var tick := CheckBox.new()
	tick.name = entry.id
	tick.text = entry.title
	tick.button_pressed = true
	tick.focus_mode = Control.FOCUS_NONE
	tick.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	UIStyle.set_font_size(tick, 15)
	tick.toggled.connect(func(_on: bool): _sync_total())
	line.add_child(tick)
	var detail := String.humanize_size(int(entry.bytes))
	if not str(entry.installed).is_empty():
		detail = "%s → %s  ·  %s" % [entry.installed, entry.version, detail]
		# Its files must not change underneath a running city.
		if download.pack_in_use.call(entry.id):
			tick.set_pressed_no_signal(false)
			tick.disabled = true
			detail = "In use by this city. Update it from the main menu."
	var size := Label.new()
	size.text = detail
	size.add_theme_color_override("font_color", UIStyle.TEXT_DIM)
	UIStyle.set_font_size(size, 13)
	line.add_child(size)
	_list.add_child(OptionsRows.frame(line))
	_ticks[entry.id] = tick

func _ticked() -> Array:
	return _offers.filter(func(entry: Dictionary) -> bool: return _ticks[entry.id].button_pressed)

func _sync_total() -> void:
	var total := _bytes(_ticked())
	_primary.text = "DOWNLOAD %s" % String.humanize_size(total) if total > 0 else "DOWNLOAD"
	_primary.disabled = total == 0

static func _bytes(packs: Array) -> int:
	return packs.reduce(func(sum: int, entry: Dictionary) -> int: return sum + int(entry.bytes), 0)

func _not_now() -> void:
	download.decline(_offers)
	_close()

# Downloads the ticked packs, after asking about those the player has changed.
func _start() -> void:
	_queue = _ticked()
	_installed.clear()
	_done_bytes = 0
	_show("Checking the installed packs…", null, "", Callable(), "", Callable())
	for entry: Dictionary in _queue.duplicate():
		if await download.changed_by_player(entry) and not await _ask(entry):
			_queue.erase(entry)
	_total_bytes = _bytes(_queue)
	_fetch_queue()

func _ask(entry: Dictionary) -> bool:
	_show("You have changed your copy of %s (version %s), or it was not installed from a pack file. Replace it with version %s? Your copy moves to the system Trash."
			% [entry.title, entry.installed, entry.version], null,
		"Keep mine", func(): _answered.emit(false), "Replace", func(): _answered.emit(true))
	_on_escape = _on_secondary
	return await _answered

func _fetch_queue() -> void:
	_bar.max_value = maxi(_total_bytes, 1)
	_bar.value = _done_bytes
	while not _queue.is_empty():
		var entry: Dictionary = _queue[0]
		_show("Downloading %s…" % entry.title, _bar, "Cancel", _cancel, "", Callable())
		var error := await download.fetch(entry)
		if error == PackDownload.CANCELLED:
			_queue.clear()
			_choose()
			return
		if not error.is_empty():
			_show("%s was not installed.\n%s" % [entry.title, error], null, "Close", _close, "Try again", _fetch_queue)
			_on_escape = _close
			return
		_installed.append(entry.title)
		_done_bytes += int(entry.bytes)
		_queue.pop_front()
	_finish()

func _cancel() -> void:
	_secondary.visible = false
	_text.text = "Cancelling…"
	download.cancel()

# What is left unticked or was kept is an answer too, once the rest is installed.
func _finish() -> void:
	if _from_menu:
		download.decline(download.offers(false))
	if _installed.is_empty():
		_close()
		return
	_show("Installed: %s.\nBuildings are there from the next city you start or load; music is ready at once." % ", ".join(_installed),
		null, "", Callable(), "Close", _close)
	_on_escape = _close

func _close() -> void:
	if _from_menu:
		OptionsRows.fade_covered(get_tree(), 1.0)
	closed.emit()
	queue_free()
