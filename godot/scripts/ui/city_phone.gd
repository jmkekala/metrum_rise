# SPDX-License-Identifier: GPL-3.0-or-later

## The city view's phone (docs/ui.md "The city's phone"), up on Tab: what the player can act on
## (`city_to_do.gd`), and the city's money, people and zones, each zone with a page of its own. When something new
## comes while it is down it rings and peeks up (`city_ring.gd`), unless its bell is off. MainUI opens
## it and hands it the figures it shows elsewhere too.
extends "res://scripts/ui/phone_look.gd"

const CityStatusPanel := preload("res://scripts/ui/city_status_panel.gd")
const Growth := preload("res://scripts/ui/city_growth.gd")
const ToDo := preload("res://scripts/ui/city_to_do.gd")
const Ring := preload("res://scripts/ui/city_ring.gd")
const GameSettings := preload("res://scripts/core/game_settings.gd")
const SoundEvents := preload("res://scripts/audio/sound_events.gd")
const Coin := preload("res://assets/ui/icons/money.svg")
const People := preload("res://assets/ui/icons/agents.svg")
const ICONS := {
	"dead": preload("res://assets/ui/icons/cross.svg"),
	"bins": preload("res://assets/ui/icons/waste.svg"),
	"graves": preload("res://assets/ui/icons/cross.svg"),
	"lots": preload("res://assets/ui/icons/residential.svg"),
	"jam": preload("res://assets/ui/icons/junction.svg"),
	"stranded": preload("res://assets/ui/icons/agents.svg"),
	"hearses": preload("res://assets/ui/icons/cross.svg"),
	"beds": preload("res://assets/ui/icons/healthcare.svg"),
	"ambulances": preload("res://assets/ui/icons/healthcare.svg"),
	"school": preload("res://assets/ui/icons/education.svg"),
	"closing": preload("res://assets/ui/icons/commercial.svg"),
	"cut_off": preload("res://assets/ui/icons/agents.svg"),
	"loss": preload("res://assets/ui/icons/menu/budget.svg"),
	"jobs": preload("res://assets/ui/icons/job_slots.svg"),
	"shops": preload("res://assets/ui/icons/commercial.svg"),
	"to_do": preload("res://assets/ui/icons/to_do.svg"),
	"city": preload("res://assets/ui/icons/city.svg"),
	"bell": preload("res://assets/ui/icons/bell.svg"),
	"bell_off": preload("res://assets/ui/icons/bell_off.svg"),
}
const TINTS := {
	"dead": Color(0.36, 0.38, 0.46),
	"bins": Color(0.24, 0.58, 0.36),
	"graves": Color(0.36, 0.38, 0.46),
	"lots": Color(0.27, 0.52, 0.80),
	"jam": Color(0.76, 0.30, 0.24),
	"stranded": Color(0.22, 0.50, 0.72),
	"hearses": Color(0.36, 0.38, 0.46),
	"beds": Color(0.76, 0.30, 0.24),
	"ambulances": Color(0.76, 0.30, 0.24),
	"school": Color(0.72, 0.56, 0.14),
	"closing": Color(0.76, 0.30, 0.24),
	"cut_off": Color(0.22, 0.50, 0.72),
	"loss": Color(0.76, 0.30, 0.24),
	"jobs": Color(0.72, 0.56, 0.14),
	"shops": Color(0.27, 0.46, 0.80),
}
# Who tells of it.
const FROM := {
	"dead": "Undertaker", "jam": "Police", "stranded": "Police", "closing": "Owner", "cut_off": "Job seekers", "loss": "Treasurer", "bins": "Residents",
	"graves": "Cemetery", "hearses": "Cemetery", "beds": "Doctors", "ambulances": "Doctors", "school": "Parents", "jobs": "Employers", "lots": "Residents", "shops": "Residents",
}
# What a mute of it is said to be of.
const MUTES := {
	"dead": "Deaths", "jam": "Traffic jams", "stranded": "Stranded people", "closing": "Closures", "cut_off": "Ways to work", "loss": "City money", "bins": "Garbage",
	"graves": "Full cemetery", "hearses": "Late hearses", "beds": "Hospital beds", "ambulances": "Late ambulances", "school": "School places", "jobs": "Open jobs", "lots": "New homes", "shops": "New shops",
}
# The zones on the City screen: Rust's key (`get_growth_overview`), the name, the icon, the colour
# (the menu's), and the two figures its row tells.
const ZONES := [
	["residential", "Homes", preload("res://assets/ui/icons/residential.svg"), Color(0.24, 0.58, 0.36),
		[["housing_needed", "%s wanted"], ["vacant_homes", "%s vacant"]]],
	["commercial", "Shops", preload("res://assets/ui/icons/commercial.svg"), Color(0.27, 0.46, 0.80),
		[["shops_needed", "%s needed"], ["free_lots", "%s free lots"]]],
	["industrial", "Industry", preload("res://assets/ui/icons/industrial.svg"), Color(0.72, 0.56, 0.14),
		[["jobs_needed", "%s jobs needed"], ["free_lots", "%s free lots"]]],
]

enum View { TO_DO, CITY, ZONE }

## The player chose a row that has a place.
signal place_chosen(at: Vector3)
signal economy_pressed
## The button under a row was pressed.
signal deed_chosen(row: Dictionary)

const TABS_H := 54.0
const MONEY_H := 108.0
const ZONE_H := 82.0
const BACK := Rect2(BEZEL + 6.0, 44.0, 40.0, 40.0)
const DEED_H := 50.0
const MUTE_W := 78.0
# How long the head tells what a press muted.
const TOLD_S := 3.0
# What it asks the player about as it rings, and for how long; the rest it only tells.
const ASKS: Array[String] = ["dead"]
const ASK_S := 10.0
const BELL := Rect2(PHONE.x - BEZEL - 62.0, 42.0, 48.0, 44.0)
# When `ui.phone` buzzes, from its start: the phone shakes then and is still in between.
const BUZZES: Array[Vector2] = [Vector2(0.02, 0.20), Vector2(0.34, 0.52)]
const SHAKE_HZ := 13.0
const SHAKE := 0.009

var to_do := ToDo.new()
var view := View.TO_DO
## What the phone may not cover: it rises from behind the highest of these below it.
var keep_clear: Array[Control] = []
## Whether it may ring now, the bell aside; and whether the city is still loading.
var may_ring := func() -> bool: return true
var is_loading := func() -> bool: return false
## Whether the phone rings for something new.
var bell_on := true:
	set(value):
		bell_on = value
		to_do.tells = bell_on and asks_hearse
## Whether it asks the player to drive the hearse; the bell turned on again brings it back.
var asks_hearse := true:
	set(value):
		asks_hearse = value
		to_do.tells = bell_on and asks_hearse

## The kinds that never ring and stand last, dimmed, by the button under their row; the dead have `asks_hearse`.
var muted: Array = []

var _chosen := ""
# The first row up when there are more than fit.
var _first := 0
var _ring := Ring.new()
# The kinds with news since the list was last looked at.
var _unseen := {}
# What it peeks up for, and how long it has rung.
var _peeked := ""
var _rung_s := INF
# What a press muted or not, and what that does, in the title's place.
var _told := PackedStringArray()
var _told_s := 0.0
var _growth := Growth.new()
var _scroll := ScrollContainer.new()
# Rust's growth by zone, and the zone whose page is open, one of ZONES.
var _zones := {}
var _zone: Array = ZONES[0]
var _money := 0.0
var _people := 0
var _floor := INF
var _hover := -1


func _init() -> void:
	super()
	mouse_filter = Control.MOUSE_FILTER_STOP


func _ready() -> void:
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	add_child(to_do)
	to_do.changed.connect(queue_redraw)
	to_do.asked.connect(_listen)
	bell_on = GameSettings.get_value("phone", "bell", true)
	asks_hearse = GameSettings.get_value("phone", "hearse", true)
	muted = GameSettings.get_value("phone", "muted", [])
	_ring.settle(_now_s())
	_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	_scroll.hide()
	add_child(_scroll)
	_growth.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_scroll.add_child(_growth)
	mouse_exited.connect(_point_at.bind(-1))


## Only the phone itself takes the mouse.
func _has_point(point: Vector2) -> bool:
	return _up > 0.0 and Rect2(_corner(), PHONE * UIStyle.ui_scale()).has_point(point)


## Comes up on `what`.
func open(what := View.TO_DO) -> void:
	is_open = true
	_peek_s = 0.0
	view = what
	_told_s = 0.0
	_chosen = ""
	_first = 0
	to_do.is_watched = true
	_see()
	set_process(true)


func close() -> void:
	is_open = false
	_peek_s = 0.0
	to_do.is_watched = false
	set_process(true)


## Another city is loaded.
func forget_city() -> void:
	close()
	to_do.forget_city()
	_unseen.clear()
	_ring.settle(_now_s())


func _now_s() -> float:
	return Time.get_ticks_msec() * 0.001


func _listen() -> void:
	if is_loading.call():
		_ring.settle(_now_s())
		_unseen.clear()
		return
	# Out of sight the player drives.
	var rows := to_do.rows.filter(func(row: Dictionary) -> bool: return not is_muted(row["kind"]))
	var kind := _ring.hear(rows, bell_on and not is_open and is_visible_in_tree() and may_ring.call(), _now_s())
	for fresh in _ring.fresh:
		_unseen[fresh] = true
	for unseen: String in _unseen.keys():
		if not rows.any(func(row: Dictionary) -> bool: return row["kind"] == unseen):
			_unseen.erase(unseen)
	_see()
	if not kind.is_empty():
		ring(kind)


# The list is up: whoever has the phone open on it has seen what is new.
func _see() -> void:
	if is_open and view == View.TO_DO:
		_unseen.clear()


## Whether the phone, down again after it rang, holds news nobody has looked at.
func has_news() -> bool:
	return not is_open and _peek_s <= 0.0 and not _unseen.is_empty()


## Rings once and peeks up with the row `kind`.
func ring(kind: String) -> void:
	view = View.TO_DO
	_chosen = ""
	_told_s = 0.0
	_peeked = kind
	_peek_s = ASK_S if kind in ASKS else PEEK_S
	_peek_up = PEEK + (DEED_H + 6.0) * 2.0 + 4.0 if kind in ASKS else PEEK
	_rung_s = 0.0
	SoundEvents.play("ui.phone")
	set_process(true)


## Whether it fits above what it must not cover.
func fits() -> bool:
	return _clear_y() >= (PHONE.y + FROM_CORNER.y) * UIStyle.ui_scale()


func set_stats(money: float, people: int) -> void:
	_money = money
	_people = people
	queue_redraw()


func set_growth(growth: Dictionary) -> void:
	_zones = growth
	_growth.show_zone(_zones.get(_zone[0], {}))
	queue_redraw()


func _process(delta: float) -> void:
	var floor_y := _clear_y()
	if floor_y != _floor:
		_floor = floor_y
		# Something opened where the phone is.
		if is_open and not fits():
			close()
	_rung_s += delta
	_told_s -= delta
	# Not from under the pointer.
	if _hover >= 0 and _peek_s > 0.0:
		_peek_s = maxf(_peek_s, 1.0)
	_lean = _shake()
	super(delta)
	# What it must not cover can open at any time.
	set_process(_up > 0.0 or is_open)
	_scroll.visible = view == View.ZONE and _up > 0.0
	if _scroll.visible:
		var unit := UIStyle.ui_scale()
		_scroll.position = _corner() + Vector2(BEZEL + 8.0, LIST_TOP) * unit
		_scroll.size = Vector2(_wide(), _tab_box(0).position.y - LIST_TOP - 10.0) * unit


func _shake() -> float:
	var buzzes := BUZZES.any(func(buzz: Vector2) -> bool: return _rung_s >= buzz.x and _rung_s <= buzz.y)
	return sin(_rung_s * TAU * SHAKE_HZ) * SHAKE if buzzes else 0.0


func _floor_y() -> float:
	return minf(_floor, size.y)


func _clear_y() -> float:
	var right := (FROM_CORNER.x + PHONE.x) * UIStyle.ui_scale()
	var highest := size.y
	for sheet in keep_clear:
		var box := sheet.get_global_rect()
		if sheet.is_visible_in_tree() and box.position.x < right:
			highest = minf(highest, box.position.y)
	return highest


# Everything that can be pressed: its box, what it is and which one.
func _targets() -> Array[Array]:
	var found: Array[Array] = [[_tab_box(0), "tab", View.TO_DO], [_tab_box(1), "tab", View.CITY], [BELL, "bell", null]]
	if view == View.TO_DO:
		var y := LIST_TOP
		var rows := _rows()
		for i in rows.size():
			var row: Dictionary = rows[i]
			# Peeking, only the row it rang for is up.
			if i < _first if is_open else row["kind"] != _peeked:
				continue
			if y + ROW > _tab_box(0).position.y:
				break
			found.append([Rect2(BEZEL + 8.0, y, _wide(), ROW - 6.0), "row", row])
			y += ROW
			if not is_open and row["kind"] in ASKS:
				var half := (_wide() - 6.0) * 0.5
				found.append([Rect2(BEZEL + 8.0, y - 2.0, _wide(), DEED_H), "deed", row])
				y += DEED_H + 4.0
				found.append([Rect2(BEZEL + 8.0, y, half, DEED_H), "not_now", null])
				found.append([Rect2(BEZEL + 14.0 + half, y, half, DEED_H), "never", null])
			elif is_open and row["kind"] == _chosen:
				var mute := Rect2(BEZEL + 8.0, y - 2.0, _wide(), DEED_H)
				if not row.get("deed", {}).is_empty():
					found.append([mute.grow_side(SIDE_RIGHT, -MUTE_W - 6.0), "deed", row])
					mute = mute.grow_side(SIDE_LEFT, MUTE_W - _wide())
				found.append([mute, "mute", row])
				y += DEED_H + 6.0
	elif view == View.CITY:
		found.append([Rect2(BEZEL + 8.0, LIST_TOP, _wide(), MONEY_H), "economy", null])
		for i in ZONES.size():
			found.append([Rect2(BEZEL + 8.0, LIST_TOP + MONEY_H + 10.0 + (ZONE_H + 8.0) * i, _wide(), ZONE_H), "zone", ZONES[i]])
	else:
		found.append([BACK, "back", null])
	return found


# What there is to do as it is listed: the muted kinds last.
func _rows() -> Array:
	var is_loud := func(row: Dictionary) -> bool: return not is_muted(row["kind"])
	return to_do.rows.filter(is_loud) + to_do.rows.filter(func(row: Dictionary) -> bool: return not is_loud.call(row))


# The furthest it scrolls: the last rows are up then, with room for a button among them.
func _last_first() -> int:
	return maxi(0, to_do.rows.size() - floori((_tab_box(0).position.y - LIST_TOP) / ROW))


## Whether `kind` never rings.
func is_muted(kind: String) -> bool:
	return not asks_hearse if kind == "dead" else kind in muted


func _wide() -> float:
	return PHONE.x - BEZEL * 2.0 - 16.0


func _tab_box(i: int) -> Rect2:
	var half := _wide() * 0.5
	return Rect2(BEZEL + 8.0 + half * i, PHONE.y - BEZEL - TABS_H - 10.0, half, TABS_H)


func _gui_input(event: InputEvent) -> void:
	if not (event is InputEventMouseButton or event is InputEventMouseMotion):
		return
	accept_event()
	if event is InputEventMouseButton and event.pressed and is_open and view == View.TO_DO:
		var step := int(event.button_index == MOUSE_BUTTON_WHEEL_DOWN) - int(event.button_index == MOUSE_BUTTON_WHEEL_UP)
		_first = clampi(_first + step, 0, _last_first())
		queue_redraw()
	var at: Vector2 = (event.position - _corner()) / UIStyle.ui_scale()
	var targets := _targets()
	var on := targets.find_custom(func(target: Array) -> bool: return target[0].has_point(at))
	_point_at(on)
	if not (event is InputEventMouseButton and event.pressed and event.button_index == MOUSE_BUTTON_LEFT):
		return
	if not is_open and (on < 0 or targets[on][1] not in ["deed", "not_now", "never"]):
		SoundEvents.pressed()
		open()
	elif on >= 0:
		_press(targets[on][1], targets[on][2])


func _point_at(target: int) -> void:
	if target != _hover:
		_hover = target
		queue_redraw()


func _press(what: String, which: Variant) -> void:
	SoundEvents.pressed()
	match what:
		"tab":
			view = which
			_see()
		"zone":
			view = View.ZONE
			_zone = which
			_growth.show_zone(_zones.get(_zone[0], {}))
			_scroll.scroll_vertical = 0
		"back": view = View.CITY
		"economy": economy_pressed.emit()
		"deed": deed_chosen.emit(which)
		"bell":
			bell_on = not bell_on
			GameSettings.set_value("phone", "bell", bell_on)
			if bell_on:
				_ask_for_hearse(true)
			_tell("Phone unmuted" if bell_on else "Phone muted", "Messages ring again" if bell_on else "Messages won't ring")
		"mute":
			_mute(which["kind"], not is_muted(which["kind"]))
			_chosen = ""
		"not_now":
			_unseen.erase(_peeked)
			_peek_s = 0.0
		"never":
			_unseen.erase(_peeked)
			_peek_s = 0.0
			_ask_for_hearse(false)
		"row":
			_chosen = which["kind"]
			if which.has("at"):
				place_chosen.emit(which["at"])
	set_process(true)
	queue_redraw()


func _tell(what: String, then: String) -> void:
	_told = [what, then]
	_told_s = TOLD_S


func _mute(kind: String, on: bool) -> void:
	# A wish never rings, and nothing does with the bell off: then only its place changes.
	var rings := bell_on and kind not in Ring.SILENT
	_tell(MUTES[kind] + (" muted" if on else " unmuted"),
		("Won't ring" if on else "Will ring again") if rings else ("Moved to the bottom" if on else "Moved back up"))
	if kind == "dead":
		_ask_for_hearse(not on)
		return
	if on:
		muted.append(kind)
	else:
		muted.erase(kind)
	GameSettings.set_value("phone", "muted", muted)


func _ask_for_hearse(on: bool) -> void:
	asks_hearse = on
	GameSettings.set_value("phone", "hearse", on)


func _draw() -> void:
	if _up <= 0.0:
		return
	var tells := _told_s > 0.0
	_draw_case("" if tells else ["To do", "City", ""][view])
	if tells:
		var left := BACK.end.x + 4.0 if view == View.ZONE else BEZEL + 20.0
		_text(Vector2(left, 59.0), _told[0], 19, UIStyle.TEXT_PRIMARY, BELL.position.x - 6.0 - left)
		_text(Vector2(left, 79.0), _told[1], 15, UIStyle.TEXT_DIM, BELL.position.x - 6.0 - left)
	elif view == View.ZONE:
		_text(Vector2(BACK.end.x + 4.0, 72.0), _zone[1], 26, UIStyle.TEXT_PRIMARY)
	_first = mini(_first, _last_first())
	var targets := _targets()
	for i in targets.size():
		var box: Rect2 = targets[i][0]
		match targets[i][1]:
			"tab":
				var is_here: bool = (view == View.TO_DO) == (targets[i][2] == View.TO_DO)
				_draw_tab(box, targets[i][2], is_here, i == _hover)
			"row":
				_draw_row(box, targets[i][2], i == _hover)
			"mute": _draw_button(box, "Unmute" if is_muted(targets[i][2]["kind"]) else "Mute", Color(LIT, 0.16) if i == _hover else LIT, UIStyle.TEXT_PRIMARY, 16)
			"deed":
				var deed: String = targets[i][2]["deed"]["text"]
				_draw_button(box, deed, Color(UIStyle.HUD_ACCENT, 0.85) if i == _hover else UIStyle.HUD_ACCENT, BODY,
					18 if _width(deed, 18) <= box.size.x - 16.0 else 16)
			"not_now": _draw_button(box, "Not now", Color(LIT, 0.16) if i == _hover else LIT, UIStyle.TEXT_PRIMARY, 16)
			"never": _draw_button(box, "Don't ask again", Color(LIT, 0.16) if i == _hover else LIT, UIStyle.TEXT_PRIMARY, 16)
			"bell":
				if i == _hover:
					_panel(box, LIT, 14)
				draw_texture_rect(ICONS["bell" if bell_on else "bell_off"], Rect2(box.get_center() - Vector2.ONE * 13.0, Vector2.ONE * 26.0), false,
					UIStyle.TEXT_PRIMARY if bell_on else UIStyle.TEXT_DIM)
			"economy": _draw_money(box, i == _hover)
			"zone": _draw_zone(box, targets[i][2], i == _hover)
			"back":
				if i == _hover:
					_panel(box, LIT, 14)
				_chevron(box.get_center(), -1.0, UIStyle.TEXT_PRIMARY, 9.0)
	if view == View.TO_DO and is_open:
		var x := PHONE.x * 0.5
		for more: Array in [[_first > 0, Vector2(x, LIST_TOP - 5.0), -1.0], [_first < _last_first(), Vector2(x, _tab_box(0).position.y - 8.0), 1.0]]:
			if more[0]:
				draw_polyline(PackedVector2Array([more[1] + Vector2(-9.0, -4.0 * more[2]), more[1] + Vector2(0.0, 4.0 * more[2]),
					more[1] + Vector2(9.0, -4.0 * more[2])]), UIStyle.TEXT_DIM, 2.0, true)
	if view == View.TO_DO and to_do.rows.is_empty():
		_text(Vector2(BEZEL + 20.0, LIST_TOP + 34.0), "Nothing right now", 18, UIStyle.TEXT_DIM)


func _draw_tab(box: Rect2, which: View, is_here: bool, is_hovered: bool) -> void:
	if is_here or is_hovered:
		_panel(box, LIT if is_here else Color(LIT, LIT.a * 0.5), 20)
	var text := "To do" if which == View.TO_DO else "City"
	var ink := UIStyle.TEXT_PRIMARY if is_here else UIStyle.TEXT_DIM
	var left := box.get_center().x - (_width(text, 18) + 32.0) * 0.5
	draw_texture_rect(ICONS["to_do" if which == View.TO_DO else "city"], Rect2(left, box.get_center().y - 11.0, 22.0, 22.0), false, ink)
	_text(Vector2(left + 32.0, box.get_center().y + 6.0), text, 18, ink)
	if which == View.TO_DO and not _unseen.is_empty():
		draw_circle(Vector2(left + 22.0, box.get_center().y - 10.0), 4.0, UIStyle.HUD_ACCENT, true, -1.0, true)


func _draw_row(box: Rect2, row: Dictionary, is_hovered: bool) -> void:
	if row["kind"] == _chosen or is_hovered:
		_panel(box, LIT if row["kind"] == _chosen else Color(LIT, LIT.a * 0.5), 16)
	var is_quiet := is_muted(row["kind"])
	_badge(box, UIStyle.TEXT_DIM.darkened(0.4) if is_quiet else TINTS[row["kind"]], ICONS[row["kind"]])
	var left := box.position.x + 68.0
	var room := box.end.x - 12.0 - left
	_text(Vector2(left, box.get_center().y - 19.0), FROM[row["kind"]], 13, UIStyle.TEXT_DIM, room)
	_text(Vector2(left, box.get_center().y + 2.0), row["title"], 19, UIStyle.TEXT_DIM if is_quiet else UIStyle.TEXT_PRIMARY, room)
	_text(Vector2(left, box.get_center().y + 22.0), row["detail"], 15, UIStyle.TEXT_DIM, room)


func _draw_button(box: Rect2, text: String, fill: Color, ink: Color, letters := 18) -> void:
	_panel(box, fill, 14)
	_text(Vector2(box.get_center().x - _width(text, letters) * 0.5, box.get_center().y + 6.0), text, letters, ink)


func _draw_money(box: Rect2, is_hovered: bool) -> void:
	_panel(box, LIT if is_hovered else Growth.CARD, 16)
	# The coin stands where the rows below have their badges.
	draw_texture_rect(Coin, Rect2(box.position.x + 11.0, box.get_center().y - 23.0, 46.0, 46.0), false)
	var left := box.position.x + 68.0
	_text(Vector2(left, box.position.y + 27.0), "Economy", 19, UIStyle.TEXT_PRIMARY)
	_text(Vector2(left, box.position.y + 60.0), CityStatusPanel.format_currency(_money), 28, UIStyle.TEXT_PRIMARY,
		box.end.x - 34.0 - left)
	draw_texture_rect(People, Rect2(left, box.position.y + 74.0, 20.0, 20.0), false, UIStyle.TEXT_DIM)
	_text(Vector2(left + 27.0, box.position.y + 90.0), CityStatusPanel.format_count(_people) + (" person" if _people == 1 else " people"), 17, UIStyle.TEXT_DIM)
	_chevron(Vector2(box.end.x - 18.0, box.get_center().y), 1.0, UIStyle.TEXT_DIM)


func _draw_zone(box: Rect2, zone: Array, is_hovered: bool) -> void:
	_panel(box, LIT if is_hovered else Growth.CARD, 16)
	_badge(box, zone[3], zone[2])
	var left := box.position.x + 68.0
	var right := box.end.x - 34.0
	var entry: Dictionary = _zones.get(zone[0], {})
	_text(Vector2(left, box.position.y + 27.0), zone[1], 19, UIStyle.TEXT_PRIMARY)
	_text(Vector2(left, box.position.y + 48.0), zone_line(zone, entry), 15, UIStyle.TEXT_DIM, right - left)
	# The bar of the demand meter.
	var bar := Rect2(left, box.end.y - 15.0, right - left, 5.0)
	_panel(bar, LIT, 2)
	var filled := bar.size.x * clampf(float(entry.get("bar", 0.0)), 0.0, 1.0)
	if filled >= 1.0:
		_panel(Rect2(bar.position, Vector2(filled, bar.size.y)), Color(zone[3]).lightened(0.25), 2)
	_chevron(Vector2(box.end.x - 18.0, box.get_center().y), 1.0, UIStyle.TEXT_DIM)


## What `zone`'s row says under its name; its page tells what Rust waits for before its first assessment.
func zone_line(zone: Array, entry: Dictionary) -> String:
	var figures: Dictionary = entry.get("figures", {})
	if figures.is_empty():
		return "Not counted yet"
	var said := PackedStringArray()
	for figure: Array in zone[4]:
		if figures.has(figure[0]):
			var count := int(figures[figure[0]])
			said.append((figure[1] % CityStatusPanel.format_count(count)).replace("lots", "lot" if count == 1 else "lots").replace("jobs", "job" if count == 1 else "jobs"))
	return ", ".join(said)


# A small arrow, to the right (1) or back (-1).
func _chevron(at: Vector2, way: float, ink: Color, half := 6.0) -> void:
	draw_polyline(PackedVector2Array([at + Vector2(-0.5 * way, -1.0) * half, at + Vector2(0.5 * way, 0.0) * half,
		at + Vector2(-0.5 * way, 1.0) * half]), ink, 2.0, true)
