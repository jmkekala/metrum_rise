# SPDX-License-Identifier: GPL-3.0-or-later

## Signs over buildings with a trouble that lasts, for now only garbage left beside the bins
## (docs/ui.md "Signs over buildings"): one over each building where there is room on the screen, else
## one for a street with the number of its buildings, and further out one for several streets. Which
## buildings comes from the simulation; this layer groups, draws and answers clicks.
## O(streets in view) five times a second and O(signs) a frame while the view moves or a sign comes, goes
## or slides; O(1) else.
##
## Rust methods called: get_building_signs()
class_name BuildingSigns
extends Control

const Icon := preload("res://assets/ui/icons/bin_overfull.svg")
const UIStyle := preload("res://scripts/ui/ui_style.gd")
const FontBold := preload("res://assets/ui/fonts/OpenSans_SemiCondensed-Bold.ttf")

const FLOATS := 6
## A building gets its sign once garbage has lain there so long.
const MIN_DAYS := 2
const ASK_S := 1.0
const GROUP_S := 0.2
const FADE_S := 0.3
const SIZE := 32.0
const NUMBER_SIZE := 14
const INK := Color("15191b")
# How near each other two signs may stand on the screen, in signs; those already apart come nearer
# and those already joined go further before that changes.
const APART := 1.25
const STREETS_APART := 2.0
const SLACK := 1.25
# Over the roof, and the least and most a click on a group frames.
const OVER_ROOF_M := 1.0
const FRAME_M := Vector2(45.0, 600.0)
# The light falls to so much from this sun elevation to that.
const NIGHT := 0.72
const DUSK_DEG := 4.0
const DARK_DEG := -6.0


class Sign:
	## Where it stands and where it should, in the world.
	var at := Vector3.ZERO
	var goal := Vector3.ZERO
	var count := 1
	## How far its buildings reach from its middle.
	var reach := 0.0
	var alpha := 0.0
	var stays := true


class Street:
	var id := 0
	var days := 0.0
	var middle := Vector3.ZERO
	var buildings := PackedVector3Array()


var simulation_node: Node
var input_manager: Node

var _streets: Array[Street] = []
# By building or street.
var _signs := {}
# The streets that show their buildings, and which street's sign each of the others shares.
var _split: Dictionary[int, bool] = {}
var _joined: Dictionary[int, int] = {}
var _ask_wait := 0.0
var _group_wait := 0.0
# What the signs were last placed for, whether they were grouped for that, and whether one still moves
# or fades.
var _seen_from := []
var _is_grouped := false
var _is_easing := false
var _plate := StyleBoxFlat.new()


func _ready() -> void:
	set_anchors_preset(Control.PRESET_FULL_RECT)
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	texture_filter = CanvasItem.TEXTURE_FILTER_LINEAR_WITH_MIPMAPS
	_plate.bg_color = UIStyle.SIGN_YELLOW
	_plate.border_color = INK
	set_process(simulation_node.has_method("get_building_signs"))


## Opens the card of the building whose sign is at `point`, or goes to a group's. Whether one was.
func click(point: Vector2) -> bool:
	var camera := get_viewport().get_camera_3d()
	if not visible or camera == null:
		return false
	var found: Sign
	for sign_: Sign in _in_order(camera):
		if sign_.stays and _symbol(camera, sign_).has_point(point):
			found = sign_
	if found == null:
		return false
	if found.count == 1:
		input_manager.building_inspector.try_inspect(found.goal, point, false, false)
	else:
		camera.focus_on(found.goal, clampf(found.reach, FRAME_M.x, FRAME_M.y))
	return true


func _process(delta: float) -> void:
	visible = _is_shown()
	if not visible:
		return
	_ask_wait -= delta
	if _ask_wait <= 0.0:
		_ask()
	var camera := get_viewport().get_camera_3d()
	if camera == null:
		return
	var seen_from := [camera.global_transform, camera.fov, get_viewport_rect().size, UIStyle.scaled_px(SIZE)]
	var moves := seen_from != _seen_from
	_seen_from = seen_from
	_is_grouped = _is_grouped and not moves
	_group_wait -= delta
	if _group_wait <= 0.0 and not _is_grouped:
		_group_wait = GROUP_S
		_group(camera)
		_is_grouped = true
		_is_easing = true
		# A number may have changed where nothing moves.
		moves = true
	if _is_easing:
		_is_easing = _ease(delta)
	if moves or _is_easing:
		queue_redraw()


# Brings each sign nearer to its place and its look. Whether one was not there yet.
func _ease(delta: float) -> bool:
	var moves := false
	for key: Variant in _signs.keys():
		var sign_: Sign = _signs[key]
		var alpha := move_toward(sign_.alpha, 1.0 if sign_.stays else 0.0, delta / FADE_S)
		moves = moves or alpha != sign_.alpha or sign_.at != sign_.goal
		sign_.alpha = alpha
		sign_.at = sign_.at.lerp(sign_.goal, 1.0 - exp(-delta / (FADE_S * 0.4)))
		if sign_.at.distance_squared_to(sign_.goal) < 0.01:
			sign_.at = sign_.goal
		if alpha == 0.0 and not sign_.stays:
			_signs.erase(key)
	return moves


# With nothing being built, and the city's windows on the screen: they go while the player drives.
func _is_shown() -> bool:
	var ui := input_manager.get_node_or_null("../MainUI") as CanvasLayer
	return (ui == null or ui.visible) and not UIStyle.is_game_covered(get_tree()) \
		and input_manager.current_tool in [input_manager.Tool.NONE, input_manager.Tool.SELECT, input_manager.Tool.AGENT]


func _ask() -> void:
	var answer: Variant = simulation_node.get_building_signs(MIN_DAYS)
	# While the simulation is busy the signs stay as they are.
	if answer is bool:
		return
	_ask_wait = ASK_S
	set_rows(answer)


## Takes the buildings as `get_building_signs()` gives them.
func set_rows(rows: PackedFloat32Array) -> void:
	_is_grouped = false
	var streets: Dictionary[int, Street] = {}
	for i in range(0, rows.size(), FLOATS):
		var id := int(rows[i + 4])
		if not streets.has(id):
			streets[id] = Street.new()
			streets[id].id = id
		var street := streets[id]
		street.buildings.append(Vector3(rows[i], rows[i + 1] + OVER_ROOF_M, rows[i + 2]))
		street.days = maxf(street.days, rows[i + 3])
	_streets.assign(streets.values())
	for street in _streets:
		for at in street.buildings:
			street.middle += at / street.buildings.size()
	# The first of neighbours that share a sign: the longest waiting.
	_streets.sort_custom(func(a: Street, b: Street) -> bool: return a.days > b.days or (a.days == b.days and a.id < b.id))


# Which signs there are, seen from `camera`.
func _group(camera: Camera3D) -> void:
	for sign_: Sign in _signs.values():
		sign_.stays = false
	var size_ := UIStyle.scaled_px(SIZE)
	var view := get_viewport_rect().grow(size_ * 3.0)
	var split: Dictionary[int, bool] = {}
	var joined: Dictionary[int, int] = {}
	# The streets with a sign for all, by square of the screen, and what each stands for.
	var squares: Dictionary[Vector2i, Array] = {}
	var members: Dictionary[int, Array] = {}
	var places: Dictionary[int, Vector2] = {}
	var side := size_ * STREETS_APART * SLACK
	for street in _streets:
		if street.buildings.size() > 1 and _has_room(camera, view, street, size_):
			split[street.id] = true
			for at in street.buildings:
				_put(at, PackedVector3Array([at]))
			continue
		if camera.is_position_behind(street.middle):
			continue
		var place := camera.unproject_position(street.middle)
		if not view.has_point(place):
			continue
		var square := Vector2i((place / side).floor())
		var with := street.id
		var least := INF
		for x in range(square.x - 1, square.x + 2):
			for y in range(square.y - 1, square.y + 2):
				for other: int in squares.get(Vector2i(x, y), []):
					var far := places[other].distance_to(place)
					var room := side if _joined.get(street.id, -1) == other else size_ * STREETS_APART
					if far < room and far < least:
						least = far
						with = other
		joined[street.id] = with
		if with == street.id:
			places[with] = place
			squares.get_or_add(square, []).append(with)
			members[with] = []
		members[with].append(street)
	for first: int in members:
		var all := PackedVector3Array()
		for street: Street in members[first]:
			all.append_array(street.buildings)
		_put(first, all)
	_split = split
	_joined = joined


# Whether no two buildings' signs of `street` would stand on each other.
func _has_room(camera: Camera3D, view: Rect2, street: Street, size_: float) -> bool:
	var room := size_ * (1.0 if _split.has(street.id) else APART)
	var places := PackedVector2Array()
	var is_seen := false
	for at in street.buildings:
		# One beside or behind the camera is out of sight, and near.
		if camera.is_position_behind(at):
			continue
		var place := camera.unproject_position(at)
		is_seen = is_seen or view.has_point(place)
		for other in places:
			if absf(other.x - place.x) < room and absf(other.y - place.y) < room:
				return false
		places.append(place)
	return is_seen


# The sign of `buildings`; a single one is known by its place, a group by its first street.
func _put(key: Variant, buildings: PackedVector3Array) -> void:
	var middle := Vector3.ZERO
	for at in buildings:
		middle += at / buildings.size()
	if buildings.size() == 1:
		key = buildings[0]
		middle = buildings[0]
	var sign_: Sign = _signs.get(key)
	if sign_ == null:
		sign_ = Sign.new()
		sign_.at = middle
		_signs[key] = sign_
	sign_.goal = middle
	sign_.count = buildings.size()
	sign_.stays = true
	sign_.reach = 0.0
	for at in buildings:
		sign_.reach = maxf(sign_.reach, at.distance_to(middle))


# Those before the camera, the nearest last.
func _in_order(camera: Camera3D) -> Array[Sign]:
	var out: Array[Sign] = []
	for sign_: Sign in _signs.values():
		if not camera.is_position_behind(sign_.at):
			out.append(sign_)
	var eye := camera.global_position
	out.sort_custom(func(a: Sign, b: Sign) -> bool: return a.at.distance_squared_to(eye) > b.at.distance_squared_to(eye))
	return out


# Where the symbol is on the screen: over the number, whose plate stands on the roof.
func _symbol(camera: Camera3D, sign_: Sign) -> Rect2:
	var size_ := Vector2.ONE * UIStyle.scaled_px(SIZE)
	var foot := camera.unproject_position(sign_.at)
	if sign_.count > 1:
		foot.y -= _plate_height()
	return Rect2((foot - Vector2(size_.x * 0.5, size_.y)).round(), size_)


func _plate_height() -> float:
	return roundf(UIStyle.scaled_font_size(NUMBER_SIZE) * 1.5)


func _draw() -> void:
	var camera := get_viewport().get_camera_3d()
	if camera == null:
		return
	var light := lerpf(NIGHT, 1.0, smoothstep(DARK_DEG, DUSK_DEG, SceneLighting.current_sun_elevation_deg))
	var font_size := UIStyle.scaled_font_size(NUMBER_SIZE)
	var line := UIStyle.scaled_px(1.5)
	_plate.set_border_width_all(int(line))
	_plate.set_corner_radius_all(int(UIStyle.scaled_px(4.0)))
	for sign_ in _in_order(camera):
		var tint := Color(light, light, light, sign_.alpha)
		var symbol := _symbol(camera, sign_)
		var shade := Color(0.0, 0.0, 0.0, 0.16 * sign_.alpha)
		for grow in 2:
			draw_texture_rect(Icon, Rect2(symbol.position + Vector2(0.0, line), symbol.size).grow(line * grow), false, shade)
		draw_texture_rect(Icon, symbol, false, tint)
		if sign_.count == 1:
			continue
		var text := str(sign_.count)
		var wide := FontBold.get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size).x
		var tall := _plate_height()
		var plate := Rect2(roundf(symbol.get_center().x - wide * 0.5 - tall * 0.3), symbol.end.y, ceilf(wide + tall * 0.6), tall)
		_plate.bg_color = Color(UIStyle.SIGN_YELLOW * light, sign_.alpha)
		_plate.border_color = Color(INK, sign_.alpha)
		draw_style_box(_plate, plate)
		var base := plate.position.y + (tall + FontBold.get_ascent(font_size) - FontBold.get_descent(font_size)) * 0.5
		draw_string(FontBold, Vector2(plate.get_center().x - wide * 0.5, base), text, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size, Color(INK, sign_.alpha))
