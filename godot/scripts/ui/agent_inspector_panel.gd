# SPDX-License-Identifier: GPL-3.0-or-later

## The inspected person's, lorry's or service vehicle's card, filled by `agent_inspector.gd`: the sibling of the
## building inspector's, on the same sheet (`building_card.gd`), light by day and dark by night.
##
## Top to bottom: who it is and how they travel or where they are; where they are going, how far
## that is and how much of the way is behind them; one yellow row when something keeps them from it;
## their home, their work, a pupil's school and a patient's hospital, and how an illness goes. A row
## with nothing to say is left out. Buildings are links (`building_pressed`), `follow_pressed` asks to
## follow them again, `close_pressed` to end the inspection.
##
## The camera keeps the person in the middle of the screen, so the card opens at the left edge. The
## title drags it, and it stays there for whoever is picked next. The keyboard stays with the game.
extends Window

## The close button was pressed.
signal close_pressed
## The Follow button was pressed.
signal follow_pressed
## A building link was pressed: `building` is the clicked building's dictionary.
signal building_pressed(building: Dictionary)

const UIStyle = preload("res://scripts/ui/ui_style.gd")
const Card = preload("res://scripts/ui/building_card.gd")
const BuildingInspector = preload("res://scripts/ui/building_inspector.gd")
const SceneLighting = preload("res://scripts/core/scene_lighting.gd")
const DriveTaxi = preload("res://scripts/tools/drive_taxi.gd")

const CARD_WIDTH := Card.SHEET_WIDTH + 2 * Card.SHADOW_PAD
const LEFT_PX := 6.0
## How far down the screen it opens, of the height it leaves free.
const DOWN_SHARE := 0.4
const TRAVEL := {
	"walking": "On foot", "car": "By car", "bike": "By bike", "bus passenger": "By bus",
	"train passenger": "By train",
}
const MARKS := {
	"walking": "trip_foot", "car": "trip_car", "bike": "trip_bike", "bus passenger": "trip_bus",
	"train passenger": "trip_train",
}
## What keeps someone from their trip, by the reason Rust gives; `%s` is the building.
const TROUBLES := {
	"stranded": "No way home",
	"walks_home": "Gave up, walking home",
	"no_way": "No way to %s",
	"no_walk_from_bay": "No path from the car park",
	"no_free_bay": "No free parking place",
	"no_way_out": "No way out to the road",
	"no_way_out_of_city": "No road out of the city",
	"no_way_to_home": "No road to their new home",
	"no_way_from_dock": "No road from the loading bay",
	"lost": "Lost their way",
}

## What a vehicle on an errand is called and what it does, by the word Rust gives; any other is a
## lorry on a delivery.
const CARRIERS := {
	"hearse": ["Hearse", "To the cemetery"],
	"ambulance": ["Ambulance", "Fetching a patient"],
	"garbage truck": ["Garbage truck", "Collecting garbage"],
}
const CARRIER := ["Lorry", "Delivery"]

## What a garbage truck and a street sweeper are doing, by the word Rust gives.
const SERVICE_DOING := {
	"round": "Looking for full bins",
	"to_bins": "Collecting garbage",
	"at_bins": "Emptying bins",
	"home": "Taking its load away",
	"at_base": "At the waste station",
}
const SWEEPER_DOING := {"round": "Sweeping the streets", "home": "On its way to the depot",
	"at_base": "At the depot"}

## How an ill person is looked after, by the word Rust gives (`CIV-04`).
const CARE := {
	"at_home": "At home without care",
	"without_care": "Without care",
	"awaits_ambulance": "Waiting for an ambulance",
	"on_the_way": "On the way to hospital",
	"in_bed": "In hospital",
}

## Schooling by tier, as Rust numbers it: none, secondary, higher (`ECON-35`).
const SCHOOLING := ["None", "Secondary", "University"]

var _parts := {}
var _look := {}
var _is_night := false
var _scale := 0.0
var _follow: Button
var _is_following := true
var _was_placed := false
var _is_filled := false
# What the card says now, to rebuild it only when a row comes or goes.
var _rows := []
var _links := {}
var _distance: Label
var _way: _Way
var _trouble := ""
# The trip on the line: whose and where to, how long it was and how far they have got.
var _trip := []
var _trip_m := 0.0
var _progress := 0.0


func _init() -> void:
	title = "Person"
	exclusive = false
	visible = false


func _ready() -> void:
	close_requested.connect(func() -> void: close_pressed.emit())
	UIStyle.keep_keyboard_with_game(self)


## Hides the card and forgets who was on it.
func close() -> void:
	_is_filled = false
	hide()


## Whether the card has someone on it to show.
func is_filled() -> bool:
	return _is_filled


## Shows the Follow button while the camera is not following them.
func set_following(following: bool) -> void:
	_is_following = following
	if _follow != null:
		_follow.visible = not following


## Fills the card from `get_agent_inspection` and `get_agent_route_lines`.
func show_agent(details: Dictionary, route: Dictionary) -> void:
	_build()
	var carrier := String(details.get("carrier", ""))
	var freight := not carrier.is_empty()
	var mode := "lorry" if freight else String(details.get("mode", ""))
	var inside: Dictionary = details.get("inside", {})
	var is_inside := String(details.get("state", "")) == "in a building"
	var to: Dictionary = details.get("destination", {})
	var home: Dictionary = {} if freight else details.get("home", {})
	var work: Dictionary = {} if freight else details.get("work", {})
	var left_m := float(route.get("remaining_m", 0.0))
	var goes := not is_inside and not to.is_empty()
	(_parts["title"] as Label).text = String(CARRIERS.get(carrier, CARRIER)[0]) if freight else DriveTaxi.name_of(
		int(details.get("render_id", 0)), int(details.get("figure", 0)))
	(_parts["subtitle"] as Label).text = _subtitle(details, is_inside, inside, home, work)
	var trouble := ""
	if details.has("trouble"):
		trouble = String(TROUBLES.get(details["trouble"], ""))
		if trouble.contains("%s"):
			var place := String(details.get("trouble_place", ""))
			trouble = trouble % (place if not place.is_empty() else "there")

	# Vehicles and families still on their way in have no age (-1); only a pupil has a school.
	var age := int(details.get("age", -1))
	var education := int(details.get("education", -1))
	var school: Dictionary = details.get("school", {})
	var hospital: Dictionary = details.get("hospital", {})
	var ill_day := int(details.get("ill_day", 0))
	var care := String(details.get("care", ""))
	var rows := [goes, trouble, home.is_empty(), work.is_empty(), age, education, school.is_empty(), hospital.is_empty(), ill_day, care]
	if rows != _rows:
		_rows = rows
		_fill(goes, trouble, not home.is_empty(), not work.is_empty(), not school.is_empty(), not hospital.is_empty())
		var card := Card.new(_parts["content"], _look)
		if ill_day > 0:
			card.line("Ill, day %d of %d" % [ill_day, int(details["ill_days"])], String(CARE.get(care, "")))
		if age >= 0:
			card.line("Age", str(age))
		if education >= 0:
			card.line("Schooling", SCHOOLING[education])
	_set_link("Going to", to)
	_set_link("Home", home)
	_set_link("Work", work)
	_set_link("School", school)
	_set_link("Hospital", hospital)
	if goes:
		_follow_trip(details, to, left_m)
		_distance.text = DriveTaxi.distance_text(left_m) if left_m > 0.0 else ""
		_way.show_way("trip_lorry" if freight else String(MARKS.get(mode, "trip_foot")), _progress,
			_place_mark(to), _look["text"], Card.look_for(_zone(to), _is_night)["ink"])
	_is_filled = true
	_fit()


## Fills the card from `get_service_inspection`: what the vehicle does, where it goes and, for a
## garbage truck, how full it is.
func show_service(details: Dictionary) -> void:
	_build()
	var collects := int(details["duty"]) == 1
	var doing := String(details["doing"])
	var place: Dictionary = details["place"]
	(_parts["title"] as Label).text = "Garbage truck" if collects else "Street sweeper"
	(_parts["subtitle"] as Label).text = String((SERVICE_DOING if collects else SWEEPER_DOING).get(doing, ""))
	var goes := doing in ["to_bins", "home"] and not place.is_empty()
	var at := doing == "at_bins" and not place.is_empty()
	var load_text := "%d%%" % roundi(float(details["load"]) * 100.0) if collects else ""
	var rows := ["service", goes, at, load_text]
	if rows != _rows:
		_rows = rows
		_fill(goes, "", false, false)
		var card := Card.new(_parts["content"], _look)
		if at:
			var line := _line(card.band(3, 3))
			line.add_child(_label("Stopped at", 14, Card.FontRegular, _look["ink"]))
			_add_link(card, line, "Stopped at", 15, Card.FontSemiBold).alignment = HORIZONTAL_ALIGNMENT_RIGHT
		if collects:
			card.row("Load", load_text, Card.meter(float(details["load"])))
	_set_link("Going to", place)
	_set_link("Stopped at", place)
	if goes:
		var left_m := float(details["left_m"])
		_follow_trip({"render_id": details["render_id"]}, place, left_m)
		_distance.text = DriveTaxi.distance_text(left_m) if left_m > 0.0 else ""
		_way.show_way("trip_lorry", _progress, _place_mark(place), _look["text"],
			Card.look_for(_zone(place), _is_night)["ink"])
	_is_filled = true
	_fit()


## The title, for tests.
func title_text() -> String:
	return (_parts["title"] as Label).text


## The line under the title, for tests.
func subtitle_text() -> String:
	return (_parts["subtitle"] as Label).text


## The yellow row's text, empty without one, for tests.
func trouble_text() -> String:
	return _trouble


## The link in the row `Going to`, `Home`, `Work`, `School` or `Hospital`, null when it is left out, for tests.
func link(row: String) -> Button:
	return _links.get(row)


## The distance left as shown, for tests.
func distance_text() -> String:
	return _distance.text if _distance != null else ""


## How much of the trip line is behind them, for tests.
func progress() -> float:
	return _progress


## Whether the Follow button shows, for tests.
func follow_offered() -> bool:
	return _follow != null and _follow.visible


# The sheet, made again when the light or the UI's size has changed.
func _build() -> void:
	var night := SceneLighting.current_sun_elevation_deg < BuildingInspector.NIGHT_SUN_DEG
	if not _parts.is_empty() and night == _is_night and _scale == UIStyle.ui_scale():
		return
	_is_night = night
	_scale = UIStyle.ui_scale()
	for child in get_children():
		remove_child(child)
		child.queue_free()
	_parts = Card.build(self)
	_look = Card.look_for("utility", night)
	Card.set_look(_parts, _look)
	_rows = []
	_links = {}
	var close_button: Button = _parts["close"]
	_follow = Button.new()
	_follow.name = "FollowButton"
	_follow.text = "Follow"
	_follow.focus_mode = Control.FOCUS_NONE
	_follow.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	_follow.size_flags_vertical = Control.SIZE_SHRINK_BEGIN
	_follow.add_theme_font_override("font", Card.FontSemiBold)
	UIStyle.set_font_size(_follow, 13)
	for state in ["normal", "hover", "pressed"]:
		var style := StyleBoxFlat.new()
		style.bg_color = Color.TRANSPARENT if state == "normal" else _look["rule"]
		style.border_color = _look["text"]
		style.set_border_width_all(maxi(1, int(UIStyle.scaled_px(1))))
		style.set_corner_radius_all(int(UIStyle.scaled_px(3)))
		style.content_margin_left = UIStyle.scaled_px(7)
		style.content_margin_right = UIStyle.scaled_px(7)
		_follow.add_theme_stylebox_override(state, style)
		_follow.add_theme_color_override("font_color" if state == "normal" else "font_%s_color" % state, _look["text"])
	_follow.pressed.connect(func() -> void: follow_pressed.emit())
	_follow.visible = not _is_following
	var header := close_button.get_parent()
	header.add_child(_follow)
	header.move_child(_follow, close_button.get_index())
	UIStyle.set_window_base_size(self, Vector2i(CARD_WIDTH, 80), Vector2i(CARD_WIDTH, 80), get_parent().get_viewport())


# The rows there are, empty.
func _fill(goes: bool, trouble: String, has_home: bool, has_work: bool, has_school := false, has_hospital := false) -> void:
	var content: VBoxContainer = _parts["content"]
	for child in content.get_children():
		content.remove_child(child)
		child.queue_free()
	_links = {}
	_distance = null
	_way = null
	var card := Card.new(content, _look)
	if goes:
		var band := card.band(5, 9)
		band.add_theme_constant_override("separation", 0)
		band.add_child(_label("Going to", 14, Card.FontRegular, _look["ink"]))
		var line := _line(band)
		_add_link(card, line, "Going to", 17, Card.FontBold)
		_distance = _label("", 15, Card.FontSemiBold, _look["text"])
		line.add_child(_distance)
		_way = _Way.new()
		_way.custom_minimum_size.y = UIStyle.scaled_px(31)
		_way.mouse_filter = Control.MOUSE_FILTER_IGNORE
		_way.texture_filter = CanvasItem.TEXTURE_FILTER_LINEAR_WITH_MIPMAPS
		band.add_child(_way)
	_trouble = trouble
	if not trouble.is_empty():
		card.notice(trouble)
	var has := {"Home": has_home, "Work": has_work, "School": has_school, "Hospital": has_hospital}
	for row: String in has:
		if not has[row]:
			continue
		var line := _line(card.band(3, 3))
		line.add_child(_label(row, 14, Card.FontRegular, _look["ink"]))
		_add_link(card, line, row, 15, Card.FontSemiBold).alignment = HORIZONTAL_ALIGNMENT_RIGHT


func _add_link(card: Card, line: HBoxContainer, row: String, font_size: int, font: Font) -> Button:
	var made := card.link(font_size, font, func() -> void:
		building_pressed.emit((_links[row] as Button).get_meta("building", {})))
	made.alignment = HORIZONTAL_ALIGNMENT_LEFT
	_links[row] = made
	line.add_child(made)
	return made


func _set_link(row: String, building: Dictionary) -> void:
	var made: Button = _links.get(row)
	if made == null:
		return
	made.text = String(building.get("name", ""))
	made.set_meta("building", building)


# "By car", "At home", "At Grocery Store".
func _subtitle(details: Dictionary, is_inside: bool, inside: Dictionary, home: Dictionary, work: Dictionary) -> String:
	if is_inside:
		var id := int(inside.get("id", -1))
		if not home.is_empty() and id == int(home["id"]):
			return "At home"
		if not work.is_empty() and id == int(work["id"]):
			return "At work"
		var place := String(inside.get("name", ""))
		return "At %s" % place if not place.is_empty() else ""
	var carrier := String(details.get("carrier", ""))
	if not carrier.is_empty():
		return String(CARRIERS.get(carrier, CARRIER)[1])
	if String(details.get("state", "")) == "moving into the city":
		return "Moving in"
	return String(TRAVEL.get(details.get("mode", ""), ""))


# Nobody knows where a trip began, so its length is judged once, from how much of the route is behind
# them; the line then never goes back.
func _follow_trip(details: Dictionary, to: Dictionary, left_m: float) -> void:
	var trip := [details.get("render_id", -1), to.get("id", -1)]
	if left_m <= 0.0:
		if trip != _trip:
			_progress = 0.0
		return
	if trip != _trip:
		_trip = trip
		_progress = 0.0
		var behind := float(details.get("path_index", 0)) / maxf(float(details.get("path_length", 0)), 1.0)
		_trip_m = left_m / (1.0 - clampf(behind, 0.0, 0.95))
	_progress = maxf(_progress, clampf(1.0 - left_m / _trip_m, 0.0, 1.0))


static func _zone(building: Dictionary) -> String:
	var kind := String(building.get("kind", ""))
	return kind if kind in ["residential", "commercial"] else "industrial"


static func _place_mark(building: Dictionary) -> String:
	return {"residential": "place_home", "commercial": "place_shop"}.get(_zone(building), "place_work")


static func _label(text: String, font_size: int, font: Font, color: Color) -> Label:
	var label := Label.new()
	label.text = text
	label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	label.add_theme_font_override("font", font)
	label.add_theme_color_override("font_color", color)
	UIStyle.set_font_size(label, font_size)
	return label


static func _line(band: VBoxContainer) -> HBoxContainer:
	var line := HBoxContainer.new()
	line.mouse_filter = Control.MOUSE_FILTER_IGNORE
	line.add_theme_constant_override("separation", int(UIStyle.scaled_px(8)))
	band.add_child(line)
	return line


# As tall as its rows; at the left edge until the player has put it elsewhere.
func _fit() -> void:
	var wanted := (get_child(0) as Control).get_combined_minimum_size()
	size = Vector2i(int(UIStyle.scaled_px(CARD_WIDTH)), int(wanted.y))
	var screen := get_parent().get_viewport()
	if not _was_placed:
		_was_placed = true
		var free := screen.get_visible_rect().size.y - size.y
		position = Vector2i(int(UIStyle.scaled_px(LEFT_PX)), int(maxf(UIStyle.WINDOW_TOP_MARGIN, free * DOWN_SHARE)))
	UIStyle.keep_window_bottom_on_screen(self, screen)


# The way to the destination: dark up to the traveller, who stands on it, and the destination's mark at
# its right end.
class _Way extends Control:
	const Marks := Card.MARK_DIR
	const FAINT := 0.17
	const LINE_PX := 3.0
	const FOOT_PX := 4.0
	const END_PX := 30.0
	const PLACE_PX := 19.0

	var _mark := ""
	var _place := ""
	var _share := 0.0
	var _dark := Color.WHITE
	var _ink := Color.WHITE

	func show_way(mark: String, share: float, place: String, dark: Color, ink: Color) -> void:
		if [mark, share, place, dark, ink] == [_mark, _share, _place, _dark, _ink]:
			return
		_mark = mark
		_share = share
		_place = place
		_dark = dark
		_ink = ink
		queue_redraw()

	func _draw() -> void:
		if _mark.is_empty():
			return
		var px := UIStyle.ui_scale()
		var wide := size.x - END_PX * px
		var top := size.y - (FOOT_PX + LINE_PX) * px
		draw_rect(Rect2(0.0, top, wide, LINE_PX * px), Color(_dark, FAINT))
		draw_rect(Rect2(0.0, top, wide * _share, LINE_PX * px), _dark)
		var tall := (17.0 if _mark == "trip_foot" else 14.0) * px
		var picture := load(Marks + _mark + ".svg") as Texture2D
		var broad := tall * picture.get_width() / picture.get_height()
		# The pictures of vehicles leave the lowest quarter empty under their wheels.
		var sunk := 0.0 if _mark == "trip_foot" else tall * 0.12
		var x := clampf(wide * _share - broad * 0.5, 0.0, wide - broad)
		draw_texture_rect(picture, Rect2(x, top - 2.0 * px - tall + sunk, broad, tall), false, _dark)
		var side := PLACE_PX * px
		draw_texture_rect(load(Marks + _place + ".svg"), Rect2(size.x - side, size.y - side, side, side), false, _ink)
