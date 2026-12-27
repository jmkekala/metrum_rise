# SPDX-License-Identifier: GPL-3.0-or-later

## Collecting garbage (docs/vehicles.md "Garbage collection"): full bins near the truck are marked,
## and wherever the player stops beside some, a helper gets out of the cab, brings them one after
## the other to the lifter at the rear, takes them back and gets in again. A full truck is emptied in
## the hall of a waste station. drive_taxi.gd owns it, leads there and pays; drive_mode.gd draws the truck.
##
## Rust methods called: get_full_bins(), hold_garbage_bin(), empty_garbage_bin()
extends Node3D

const DriveGround := preload("res://scripts/tools/drive_ground.gd")
const DriveObstacles := preload("res://scripts/tools/drive_obstacles.gd")
const FootWay := preload("res://scripts/tools/foot_way.gd")
const Facts := preload("res://scripts/tools/garbage_facts.gd")
const GarbageBins := preload("res://scripts/renderers/garbage_bins.gd")
const TaxiSeat := preload("res://scripts/tools/taxi_seat.gd")
const UIStyle := preload("res://scripts/ui/ui_style.gd")
const WalkerBody := preload("res://scripts/tools/walker_body.gd")
const WalkerFigure := preload("res://scripts/tools/walker_figure.gd")
const WindowMaterials := preload("res://scripts/renderers/window_materials.gd")

## One plain line for the player.
signal told(line: String)
## A load of so many was tipped out.
signal emptied(load: int)

enum Step { IN_CAB, GETTING_OUT, SEARCHING, TO_BIN, GRAB, TO_LIFT, HANG, LIFT, UNHANG, TO_PLACE, SET_DOWN, TO_CAB, GETTING_IN, LEFT }

## What the truck holds, in small bins.
const FULL := 40
# How the simulation gives each full bin, and where one of its sacks rides on it.
const BIN_FLOATS := 8
const SACK_ON_SMALL := Vector3(0.0, 1.05, 0.0)
const STAND_UP_S := 3.0
const SACK_ON_BIG := Vector3(0.1, 1.16, 0.0)
# Marks are looked for this often and this near.
const LOOK_S := 0.5
const LOOK_M := 160.0
const MOST := 16
# One lit stretch of kerb serves all bins this near.
const APART_M := 16.0
# Bins this near the truck's rear are fetched, once it has stood this long.
const REACH_M := 20.0
const STAND_MPS := 0.4
const STAND_S := 0.4
const SEARCH_US := 4000
const DETOUR_M := 25.0
# On foot, without and with a bin.
const RUN_MPS := 4.8
const PUSH_MPS := 4.0
const CLIMB_MPS := 1.8
const TURN_RATE := 9.0
# The bin's middle from whoever pushes or pulls it, and from where they take hold of it.
const HOLD_M := 0.80
const TAKE_M := 1.05
const GRAB_S := 0.4
const HANG_S := 0.25
const UP_S := 1.0
const SHAKE_S := 0.4
const DOWN_S := 0.9
# A small bin is tipped onto its two wheels to be rolled, about their axle.
const TILT := 0.42
const AXLE := Vector3(0.0, 0.1, -0.28)
# Two small bins this near each other go together.
const PAIR_M := 1.6
# Bins of a shed are fetched in so many trips; the rest counts with the last.
const SHED_TRIPS := 2
const SHED_DOOR_TURN := 1.75
# A truck that drove off from the helper: from so far away they are in the cab again.
const GONE_M := 45.0
const RETURN_M := 30.0
# Emptying: the tailgate, the load, and how near the tipping place the truck stands, its nose the right way.
const GATE_S := 3.0
const TIP_S := 4.5
const TIP_M := 6.5
const NOSE := 0.8
const SACKS := 90
const SACK_COLOURS: Array[Color] = [Color(0.03, 0.03, 0.035), Color(0.55, 0.54, 0.50), Color(0.05, 0.10, 0.22),
	Color(0.22, 0.15, 0.09), Color(0.62, 0.60, 0.55), Color(0.04, 0.12, 0.06)]
const CLOTHES: Dictionary[String, Color] = {"top": Color(0.90, 0.42, 0.06), "layer": Color(0.90, 0.42, 0.06),
	"trousers": Color(0.90, 0.42, 0.06), "shoes": Color(0.05, 0.05, 0.05)}


## The helper, as taxi_seat.gd knows a passenger.
class Helper:
	var at := Vector3.ZERO
	var facing := 0.0
	var figure: WalkerFigure


## A full bin.
class Bin:
	var key := 0
	var place := 0
	var kind := 0
	var at := Vector3.ZERO
	var yaw := 0.0
	# The sacks beside it, and what it fills of the truck with them.
	var sacks := 0
	var load := 1
	# Where its shed stands, or not finite.
	var shed := Vector4.INF
	# While it is moved about, and which side of the lifter it hangs on.
	var model: Node3D
	var lid: Node3D
	var sack: Node3D
	var slot := 0.0

	var fall := Vector4.INF

	func ground() -> Vector3:
		return Vector3(fall.x, fall.y, fall.z) if fall.is_finite() else at

	func is_big() -> bool:
		return kind == GarbageBins.Kind.BIG_GREEN

	func home() -> Transform3D:
		return Transform3D(Basis(Vector3.UP, yaw), at)


var simulation_node: Node
var obstacles: DriveObstacles
var bins: GarbageBins
## The cab's door and seat, shared with drive_taxi.gd's passengers.
var seat: TaxiSeat
var step := Step.IN_CAB
var cargo := 0
## How far the lifter and the tailgate are turned up, radians.
var lifter := 0.0
var tailgate := 0.0
## The tipping place of the nearest waste station and the way a truck's nose points there; not finite without.
var tip_at := Vector3.INF
var tip_nose := Vector3.ZERO

var _van := Transform3D.IDENTITY
var _speed := 0.0
var _stood_s := 0.0
var _look_s := 0.0
var _full: Array[Bin] = []
var _marks: Dictionary[Vector3, MeshInstance3D] = {}
var _bays: Array[MeshInstance3D] = []
# Makes and lays a lit stretch of kerb: drive_taxi.gd's.
var _make_bay: Callable
var _lay_bay: Callable
var _helper: Helper
var _phase := 0.0
var _pace := 0.0
var _way: FootWay
var _line := PackedVector3Array()
var _next := 0
# Bins nobody finds a way to while the truck stands here, and those done but not told to the simulation.
var _barred: Dictionary[Array, bool] = {}
var _to_empty: Array[Array] = []
# The bins being fetched, the step's time, and how far round the helper they are swung: from, to.
var _held: Array[Bin] = []
var _step_s := 0.0
var _swing := Vector2.ZERO
# The way back is the way they came.
var _back := PackedVector3Array()
var _shed: Node3D
var _shed_open := 0.0
## A truck of the city's: nothing is marked, and it is as empty as at first whenever the helper gets out.
var is_city := false
var _shed_trips: Dictionary[int, int] = {}
var _has_emptied := false
var _tipping := -1.0
# The driver wants to go on: no further bin until the truck has moved. And the goals tried for the way home.
var _is_called := false
var _home_try := 0
var _tipped := 0
var _sacks: MultiMeshInstance3D


func _init(simulation: Node, own_bins: GarbageBins, own_seat: TaxiSeat, make_bay: Callable, lay_bay: Callable) -> void:
	simulation_node = simulation
	bins = own_bins
	seat = own_seat
	_make_bay = make_bay
	_lay_bay = lay_bay


func is_full() -> bool:
	return cargo >= FULL


## Whether the truck must stand still: the helper is out, or its load comes out.
func holds_still() -> bool:
	return not step in [Step.IN_CAB, Step.LEFT] or _tipping >= 0.0


## The driver steps on it while the helper is out, who finishes with the bin in hand and comes back.
func call_back() -> void:
	if _is_called or step in [Step.IN_CAB, Step.LEFT]:
		return
	_is_called = true
	told.emit("Wait for your partner")
	if step == Step.TO_BIN and not _held[0].shed.is_finite():
		_held.clear()
		_line.clear()
		_next = 0
		_way = null
		_go(Step.SEARCHING)


## The helper is in the cab and everything where it belongs: the player got out or changes the vehicle.
func rest() -> void:
	_put_all_back()
	_clear_marks()
	_full.clear()
	_way = null
	lifter = 0.0
	tailgate = 0.0
	if _tipping >= 0.0:
		_finish_tipping()
	_tipping = -1.0
	step = Step.IN_CAB
	if _helper != null:
		_helper.figure.queue_free()
		_helper = null
		seat.clear()
		seat.open = Vector2.ZERO
	_look_s = 0.0


## Another truck, or another city: an empty one.
func clear() -> void:
	rest()
	cargo = 0
	tip_at = Vector3.INF
	_to_empty.clear()
	if _sacks != null:
		_sacks.queue_free()
		_sacks = null


## O(bins marked), and a search for a way of SEARCH_US at most.
func advance(delta: float, van: Transform3D, speed: float) -> void:
	_van = van
	_speed = speed
	if not seat.has_doors():
		return
	if _helper == null:
		_helper = Helper.new()
		_helper.figure = WalkerFigure.new("man", CLOTHES)
		add_child(_helper.figure)
		seat.seat(_helper)
	_stood_s = _stood_s + delta if speed < STAND_MPS else 0.0
	if _stood_s <= 0.0:
		_barred.clear()
		_is_called = false
	_tell_emptied()
	_look_s -= delta
	if _look_s <= 0.0:
		_look()
	_move_marks(delta)
	_tip(delta)
	_move_helper(delta)


# --- Marks -----------------------------------------------------------------------------------

func _look() -> void:
	_look_s = LOOK_S
	if is_city:
		_look_beside()
		return
	if is_full():
		_full.clear()
		_clear_marks()
		return
	var answer: Variant = simulation_node.get_full_bins(_van.origin, LOOK_M, MOST)
	if answer is bool:
		return
	_full.clear()
	var stops: Array[Array] = []
	var marked: Dictionary[Vector3, bool] = {}
	for place: Dictionary in answer:
		var sum := _read(place)
		if sum.w == 0.0:
			continue
		var over := Vector3(sum.x, sum.y, sum.z)
		over = over / sum.w + Vector3.UP * (4.1 if place["shed"] else 2.0)
		marked[over] = true
		if not _marks.has(over):
			_marks[over] = _gem()
			_marks[over].position = over
		var stop: Vector3 = place["stop"]
		if not stops.any(func(other: Array) -> bool: return (other[0] as Vector3).distance_to(stop) < APART_M):
			stops.append([stop, place["kerb"]])
	for over: Vector3 in _marks.keys():
		if not marked.has(over):
			_marks[over].queue_free()
			_marks.erase(over)
	while _bays.size() < stops.size():
		_bays.append(_make_bay.call(UIStyle.SIGN_YELLOW))
	for i in _bays.size():
		_bays[i].visible = i < stops.size()
		if i < stops.size():
			# Along the kerb, driving on the right.
			var aside: Vector3 = stops[i][1] - stops[i][0]
			_lay_bay.call(_bays[i], stops[i][0], Vector3(aside.z, 0.0, -aside.x))


# The city's truck: the bins it stopped for, unmarked.
func _look_beside() -> void:
	var answer: Variant = simulation_node.get_full_bins(_rear(), REACH_M, 2)
	if answer is bool:
		return
	_full.clear()
	for place: Dictionary in answer:
		_read(place)


# Adds the full bins of `place` to `_full`; the sum of where they stand, and how many.
func _read(place: Dictionary) -> Vector4:
	var rows: PackedFloat32Array = place["bins"]
	var sum := Vector4.ZERO
	for i in range(0, rows.size(), BIN_FLOATS):
		var bin := Bin.new()
		bin.key = place["key"]
		bin.at = Vector3(rows[i], rows[i + 1], rows[i + 2])
		bin.yaw = rows[i + 3]
		bin.kind = int(rows[i + 4])
		bin.place = int(rows[i + 5])
		bin.fall = place.get("falls", {}).get(bin.place, Vector4.INF)
		bin.sacks = int(rows[i + 6])
		bin.load = int(rows[i + 7])
		if place["shed"]:
			bin.shed = place["shed_at"]
		if not _is_done(bin):
			_full.append(bin)
			var point := bin.ground()
			sum += Vector4(point.x, point.y, point.z, 1.0)
	return sum


func _is_done(bin: Bin) -> bool:
	return _to_empty.has([bin.key, bin.place]) or _held.any(func(held: Bin) -> bool: return held.key == bin.key and held.place == bin.place)


func _gem() -> MeshInstance3D:
	var mark := MeshInstance3D.new()
	var gem := SphereMesh.new()
	gem.radial_segments = 4
	gem.rings = 1
	gem.radius = 0.22
	gem.height = 0.62
	mark.mesh = gem
	var paint := StandardMaterial3D.new()
	paint.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	paint.albedo_color = UIStyle.SIGN_YELLOW
	mark.material_override = paint
	mark.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	add_child(mark)
	return mark


func _move_marks(delta: float) -> void:
	for over in _marks:
		_marks[over].position = over + Vector3.UP * 0.12 * sin(Time.get_ticks_msec() * 0.004)
		_marks[over].rotation.y += delta * 2.0


func _clear_marks() -> void:
	for mark: MeshInstance3D in _marks.values():
		mark.queue_free()
	_marks.clear()
	for bay in _bays:
		bay.visible = false


# The simulation is told until it has the time to listen. The city's truck empties its bins itself,
# watched or not: its helper only remembers them until it leaves.
func _tell_emptied() -> void:
	if is_city:
		return
	while not _to_empty.is_empty():
		if not simulation_node.empty_garbage_bin(_to_empty[0][0], _to_empty[0][1]):
			return
		_to_empty.pop_front()


# --- The helper ------------------------------------------------------------------------------

func _move_helper(delta: float) -> void:
	_step_s += delta
	var got_out := seat.advance(delta, _speed > STAND_MPS)
	_pace = 0.0
	var stands := _speed < STAND_MPS
	match step:
		Step.IN_CAB:
			if _stood_s > STAND_S and _tipping < 0.0 and not is_full() and not _is_called and _has_work():
				_has_emptied = false
				_shed_trips.clear()
				if is_city:
					cargo = 0
				seat.leave()
				_go(Step.GETTING_OUT)
		Step.GETTING_OUT:
			if got_out:
				_line = seat.way_off(_helper)
				_next = 0
				_go(Step.SEARCHING)
			elif seat.phase == TaxiSeat.Phase.SEATED:
				_go(Step.IN_CAB)
		Step.SEARCHING:
			# Clear of the door first.
			_follow(delta, RUN_MPS)
			if not stands:
				_go(Step.LEFT)
			elif _next >= _line.size():
				_seek()
		Step.TO_BIN:
			_follow(delta, RUN_MPS)
			_open_shed(delta, _held[0].shed.is_finite() and _line_left() < 6.5)
			if not stands:
				_put_all_back()
				_go(Step.LEFT)
			elif _next >= _line.size():
				_take_hold()
		Step.GRAB:
			_swing_round()
			if _step_s >= GRAB_S + _stand_delay():
				if _way == null:
					_find_way([_van * Vector3(0.0, 0.0, Facts.BEHIND_Z)],
							_shed_front() if _held[0].shed.is_finite() else _helper.at)
				elif _way.search(SEARCH_US):
					_leave_with_bins()
		Step.TO_LIFT:
			_follow(delta, PUSH_MPS)
			_open_shed(delta, _held[0].shed.is_finite() and _line_left() > _length_of(_line) - 5.0)
			if not stands:
				_put_all_back()
				_go(Step.LEFT)
			elif _next >= _line.size() and _roll(delta, Facts.HANGS_FROM_Z):
				_go(Step.HANG)
		Step.HANG:
			_face(_yaw_of(-_van.basis.z), delta)
			if _step_s >= HANG_S:
				_go(Step.LIFT)
		Step.LIFT:
			if _step_s < UP_S:
				_roll(delta, Facts.WAITS_Z)
			elif not _has_emptied:
				_empty_held()
			elif _step_s > UP_S + SHAKE_S + 0.3:
				_roll(delta, Facts.HANGS_FROM_Z)
			var up := smoothstep(0.0, UP_S, _step_s)
			var down := smoothstep(UP_S + SHAKE_S, UP_S + SHAKE_S + DOWN_S, _step_s)
			lifter = Facts.LIFTER_TURN * (up - down)
			if _step_s > UP_S and _step_s < UP_S + SHAKE_S:
				lifter -= 0.10 * absf(sin((_step_s - UP_S) / SHAKE_S * TAU))
			if down >= 1.0:
				lifter = 0.0
				_has_emptied = false
				_go(Step.UNHANG)
		Step.UNHANG:
			_face(_yaw_of(_van.basis.z), delta)
			if _step_s >= HANG_S:
				if _held[0].fall.is_finite():
					if _way == null:
						_find_way(_beside_bins(true), _van * Vector3(0.0, 0.0, Facts.BEHIND_Z))
						return
					if not _way.search(SEARCH_US):
						return
					if not _way.points.is_empty():
						_back = _way.points
					_way = null
				_line = _back.duplicate()
				_line.insert(0, _van * Vector3(0.0, 0.0, Facts.BEHIND_Z))
				_next = 0
				_go(Step.TO_PLACE)
		Step.TO_PLACE:
			_follow(delta, PUSH_MPS)
			_open_shed(delta, _held[0].shed.is_finite() and _line_left() < 7.0)
			if _next >= _line.size():
				_turn_bins_home()
		Step.SET_DOWN:
			_swing_round()
			_open_shed(delta, _held[0].shed.is_finite())
			if _step_s >= GRAB_S:
				_back.reverse()
				_line = PackedVector3Array() if not _held[0].shed.is_finite() else PackedVector3Array(
					[_in_shed(_held[0].shed, Facts.SHED_SILL), _in_shed(_held[0].shed, Facts.SHED_FRONT)])
				_next = 0
				_put_all_back(false)
				_way = null
				_go(Step.SEARCHING if stands else Step.LEFT)
		Step.TO_CAB:
			if not stands:
				_go(Step.LEFT)
			else:
				_follow(delta, RUN_MPS)
				if _next >= _line.size():
					seat.take(_helper)
					_go(Step.GETTING_IN)
		Step.GETTING_IN:
			if seat.phase == TaxiSeat.Phase.SEATED:
				_go(Step.IN_CAB)
			elif seat.phase == TaxiSeat.Phase.COMING and not stands:
				seat.clear()
				_go(Step.LEFT)
			elif seat.phase == TaxiSeat.Phase.COMING:
				_walk_to_door(delta)
		Step.LEFT:
			_catch_up(stands)
	if _shed != null and not step in [Step.TO_BIN, Step.GRAB, Step.TO_LIFT, Step.TO_PLACE, Step.SET_DOWN]:
		_open_shed(delta, false)
	_draw_helper(delta)
	_draw_held()


func _go(to: Step) -> void:
	step = to
	_step_s = 0.0


func _rear() -> Vector3:
	return _van * Vector3(0.0, 0.0, Facts.REAR_Z)


# The full bins in reach, nearest first.
func _in_reach() -> Array[Bin]:
	var rear := _rear()
	var found: Array[Bin] = []
	for bin in _full:
		if bin.ground().distance_to(rear) < REACH_M and absf(bin.at.y - rear.y) < 4.0 and not _barred.has([bin.key, bin.place]) and not _is_done(bin):
			found.append(bin)
	found.sort_custom(func(a: Bin, b: Bin) -> bool: return a.ground().distance_squared_to(rear) < b.ground().distance_squared_to(rear))
	return found


func _has_work() -> bool:
	return not _in_reach().is_empty()


# Looks for a way to the next bin; home to the cab without one.
func _seek() -> void:
	if _held.is_empty():
		var near := _in_reach()
		if is_full() or _is_called or near.is_empty():
			_seek_home()
			return
		_home_try = 0
		_held = [near[0]]
		for other in near:
			if (other != near[0] and not near[0].fall.is_finite() and not other.fall.is_finite()
					and not other.is_big() and not near[0].is_big() and other.key == near[0].key
					and other.at.distance_to(near[0].at) < PAIR_M):
				_held.append(other)
				break
		_way = null
	if _way == null:
		_find_way([_shed_front()] if _held[0].shed.is_finite() else _beside_bins(), _helper.at)
		return
	if not _way.search(SEARCH_US):
		return
	if _way.points.is_empty():
		for bin in _held:
			_barred[[bin.key, bin.place]] = true
		_held.clear()
		_way = null
		if _in_reach().is_empty():
			told.emit("The helper finds no way to the bins")
		return
	_line = _way.points
	_next = 1
	_way = null
	if _held[0].shed.is_finite():
		_line.append(_in_shed(_held[0].shed, Facts.SHED_SILL))
		_line.append(_beside_bins()[0])
	_go(Step.TO_BIN)


# Looks for a way to the cab's door, or to the truck's corners where a hedge is close beside it.
func _seek_home() -> void:
	var beside := seat.hinges.z + TaxiSeat.ROOM_M
	if _way == null:
		_find_way([_van * Vector3(beside, 0.0, seat.hinges.w + 1.2)] if _home_try == 0 else
			[_van * Vector3(beside, 0.0, -Facts.BEHIND_Z), _van * Vector3(beside, 0.0, Facts.BEHIND_Z)], _helper.at)
		return
	if not _way.search(SEARCH_US):
		return
	_line = _way.points
	_next = 1
	_way = null
	if _line.is_empty() and _home_try == 0:
		_home_try = 1
		return
	_home_try = 0
	if _line.is_empty():
		seat.take(_helper)
		seat.hurry()
		_go(Step.GETTING_IN)
	else:
		_go(Step.TO_CAB)


# Where the bins can be taken from: before their fronts, or beside them where a hedge is in the way.
func _beside_bins(returning := false) -> PackedVector3Array:
	var middle := _held[0].at if returning else _middle()
	var fall := _held[0].fall
	var turn := Basis(Vector3.UP, fall.w if fall.is_finite() and not returning else _held[0].yaw)
	return PackedVector3Array([middle + turn.z * TAKE_M, middle + turn.x * TAKE_M, middle - turn.x * TAKE_M])


func _middle() -> Vector3:
	return _held[0].ground() if _held.size() == 1 else _held[0].at.lerp(_held[1].at, 0.5)


func _shed_front() -> Vector3:
	return _in_shed(_held[0].shed, Facts.SHED_FRONT)


static func _in_shed(shed: Vector4, at: Vector3) -> Vector3:
	return Transform3D(Basis(Vector3.UP, shed.w), Vector3(shed.x, shed.y, shed.z)) * at


# Begins a search round the truck, the shed and the bins that stay; false until the ground is read.
func _find_way(goals: PackedVector3Array, from: Vector3) -> bool:
	var middle := from.lerp(goals[0], 0.5)
	if not obstacles.read_round(Vector2(middle.x, middle.z), from.distance_to(goals[0]) * 0.5 + 12.0):
		return false
	var keep_off: Array[FootWay.KeepOff] = [_keep_off(_van.origin, _van.basis.get_euler().y, Facts.TRUCK)]
	if not _held.is_empty() and _held[0].shed.is_finite():
		var shed := _held[0].shed
		keep_off.append(_keep_off(Vector3(shed.x, shed.y, shed.z), shed.w, Facts.SHED))
	for bin in _full:
		# Nor through those to be fetched; once they are held they are out of the way.
		if not bin.shed.is_finite() and (bin.model == null or not _held.has(bin)):
			var half := Vector2(0.9, 0.7) if bin.is_big() else Vector2(0.5, 0.6)
			if bin.fall.is_finite():
				half = GarbageBins.halves(bin.kind, true) + Vector2(0.2, 0.2)
			var yaw := bin.fall.w if bin.fall.is_finite() else bin.yaw
			keep_off.append(_keep_off(bin.ground(), yaw, Rect2(-half, half * 2.0)))
	_way = FootWay.new(simulation_node, obstacles, from, goals, keep_off, DETOUR_M)
	return true


static func _keep_off(at: Vector3, yaw: float, rect: Rect2) -> FootWay.KeepOff:
	var place := FootWay.KeepOff.new()
	place.at = Vector2(at.x, at.z)
	place.yaw = yaw
	place.rect = rect
	return place


# The bins are theirs now, and swing round them to the side they leave by.
func _take_hold() -> void:
	# A car may have moved the bin during the walk.
	for bin in _held:
		if bins._ids.has(bin.at) and bins._falls.get(bin.at, Vector4.INF) != bin.fall:
			_held.clear()
			_look_s = 0.0
			_go(Step.SEARCHING)
			return
	var truck := _van.affine_inverse()
	for i in _held.size():
		var bin := _held[i]
		simulation_node.hold_garbage_bin(bin.key, bin.place, true)
		bins.take(bin.at)
		bin.model = GarbageBins.make(bin.kind)
		add_child(bin.model)
		bin.lid = bin.model.find_child("*_lid*", true, false)
		if bin.sacks > 0:
			bin.sack = GarbageBins.make_sack(bin.key, bin.place, bin.is_big())
			bin.sack.position = SACK_ON_BIG if bin.is_big() else SACK_ON_SMALL
			bin.model.add_child(bin.sack)
		# From behind the truck the right one hangs on the right.
		bin.slot = 0.0 if bin.is_big() else Facts.SMALL_HANGS.x
	if _held.size() == 2:
		var side := Basis(Vector3.UP, _held[0].yaw).x
		var first := side.dot(_held[0].at - _held[1].at) > 0.0
		_held[0].slot = Facts.SMALL_HANGS.x if first else -Facts.SMALL_HANGS.x
		_held[1].slot = -_held[0].slot
	elif not _held[0].is_big() and (truck * _helper.at).x < 0.0:
		_held[0].slot = -Facts.SMALL_HANGS.x
	var to_bins := _middle() - _helper.at
	var out := (_in_shed(_held[0].shed, Facts.SHED_SILL) if _held[0].shed.is_finite() else _van * Vector3(0.0, 0.0, Facts.BEHIND_Z)) - _helper.at
	_swing = Vector2(_yaw_of(to_bins), _yaw_of(out))
	_way = null
	_go(Step.GRAB)


func _leave_with_bins() -> void:
	if _way.points.is_empty():
		for bin in _held:
			_barred[[bin.key, bin.place]] = true
		_put_all_back()
		_way = null
		_line.clear()
		_next = 0
		told.emit("The helper finds no way to the truck")
		_go(Step.SEARCHING)
		return
	_line = PackedVector3Array([_helper.at])
	if _held[0].shed.is_finite():
		_line.append(_in_shed(_held[0].shed, Facts.SHED_SILL))
	_line.append_array(_way.points.slice(0 if _held[0].shed.is_finite() else 1))
	_back = _line.duplicate()
	_back.reverse()
	_next = 1
	_way = null
	_go(Step.TO_LIFT)


# With the bins behind them they have come to where they took hold of them.
func _turn_bins_home() -> void:
	var home := _held[0].at if _held.size() == 1 else _middle()
	_swing = Vector2(_helper.facing + PI, _yaw_of(home - _helper.at))
	_go(Step.SET_DOWN)


# The bins go round the helper by the shorter way, who turns with them.
func _swing_round() -> void:
	var delay := _stand_delay()
	_helper.facing = lerp_angle(_swing.x, _swing.y, smoothstep(delay, delay + GRAB_S, _step_s))


func _stand_delay() -> float:
	return STAND_UP_S if step == Step.GRAB and _held[0].fall.is_finite() else 0.0


func _empty_held() -> void:
	_has_emptied = true
	for bin in _held:
		_count(bin)
	var key := _held[0].key
	if _held[0].shed.is_finite():
		_shed_trips[key] = _shed_trips.get(key, 0) + 1
		if _shed_trips[key] >= SHED_TRIPS:
			for bin in _full:
				if bin.key == key and not _held.has(bin):
					_count(bin)


func _count(bin: Bin) -> void:
	if not _to_empty.has([bin.key, bin.place]):
		cargo = mini(cargo + bin.load, FULL)
		bins.clear_sacks(bin.at)
		if bin.sack != null:
			bin.sack.queue_free()
			bin.sack = null
		_to_empty.append([bin.key, bin.place])
		_look_s = 0.0


# Whatever was moved stands in its place again; with `all` also the shed's door.
func _put_all_back(all := true) -> void:
	for bin in _held:
		if bin.model != null:
			bin.model.queue_free()
			bin.model = null
			bin.sack = null
			simulation_node.hold_garbage_bin(bin.key, bin.place, false)
			bins.take(bin.at, false)
	_held.clear()
	if all and _shed != null:
		_shed_open = 0.0
		_open_shed(0.0, false)


# --- To the cab ------------------------------------------------------------------------------

func _walk_to_door(delta: float) -> void:
	var to := seat.next_point()
	if to == Vector3.INF:
		_face(_yaw_of(-_van.basis.z), delta)
		return
	_step_to(to, RUN_MPS, delta)
	if _step_s > 15.0:
		seat.hurry()


# The truck drove off: they run after it once it stands, and are in it when nobody can see it.
func _catch_up(stands: bool) -> void:
	var far := _helper.at.distance_to(_van.origin)
	if far > GONE_M:
		seat.seat(_helper)
		_go(Step.IN_CAB)
	elif stands and _stood_s > STAND_S and far < RETURN_M:
		_line.clear()
		_next = 0
		_way = null
		_go(Step.SEARCHING)


# --- Moving ----------------------------------------------------------------------------------

func _follow(delta: float, pace: float) -> void:
	if _next < _line.size() and _step_to(_line[_next], pace, delta):
		_next += 1


# One step towards `to`; whether they are there.
func _step_to(to: Vector3, pace: float, delta: float) -> bool:
	var off := Vector2(to.x - _helper.at.x, to.z - _helper.at.z)
	var going := off.normalized() * minf(pace * delta, off.length())
	_helper.at += Vector3(going.x, 0.0, going.y)
	_helper.at.y = move_toward(_helper.at.y, _ground(_helper.at), CLIMB_MPS * delta)
	if off.length() > 0.05:
		_face(_yaw_of(Vector3(off.x, 0.0, off.y)), delta)
	_pace = pace
	return off.length() <= pace * delta + 0.02


# Along the truck's middle line behind it to `z`; whether they are there. They face the truck.
func _roll(delta: float, z: float) -> bool:
	var to := _van * Vector3(0.0, 0.0, z)
	var off := Vector2(to.x - _helper.at.x, to.z - _helper.at.z)
	if off.length() < 0.03:
		return true
	var pace := PUSH_MPS * 0.6
	var going := off.normalized() * minf(pace * delta, off.length())
	_helper.at += Vector3(going.x, 0.0, going.y)
	_helper.at.y = move_toward(_helper.at.y, _ground(_helper.at), CLIMB_MPS * delta)
	_face(_yaw_of(-_van.basis.z), delta)
	_pace = pace
	return false


func _line_left() -> float:
	var left := 0.0
	var from := _helper.at
	for i in range(_next, _line.size()):
		left += from.distance_to(_line[i])
		from = _line[i]
	return left


static func _length_of(line: PackedVector3Array) -> float:
	var length := 0.0
	for i in range(1, line.size()):
		length += line[i - 1].distance_to(line[i])
	return length


func _ground(at: Vector3) -> float:
	if not _held.is_empty() and _held[0].shed.is_finite():
		var shed := _held[0].shed
		var inside := Transform3D(Basis(Vector3.UP, shed.w), Vector3(shed.x, shed.y, shed.z)).affine_inverse() * at
		if absf(inside.x) < Facts.SHED.end.x and absf(inside.z) < Facts.SHED.end.y:
			return shed.y + Facts.SHED_SILL.y
	return maxf(DriveGround.height(simulation_node, Vector2(at.x, at.z), at.y),
		obstacles.roof_below(Vector3(at.x, at.y + DriveGround.STEP_UP_M, at.z)))


func _face(yaw: float, delta: float) -> void:
	_helper.facing = lerp_angle(_helper.facing, yaw, 1.0 - exp(-TURN_RATE * delta))


# The figures face +Z.
static func _yaw_of(way: Vector3) -> float:
	return atan2(way.x, way.z)


# --- Drawing ---------------------------------------------------------------------------------

func _draw_helper(delta: float) -> void:
	if seat.is_inside():
		return
	var figure := _helper.figure
	figure.visible = step != Step.LEFT or _helper.at.distance_to(_van.origin) <= GONE_M
	var running := clampf((_pace - 2.2) / 0.9, 0.0, 1.0)
	var walking := minf(_pace / WalkerBody.WALK_MPS, 1.0) * (1.0 - running)
	_phase = fposmod(_phase + _pace * delta / figure.stride_m(maxf(walking, WalkerBody.SLOW_REACH if running <= 0.0 else 0.0), running), 1.0)
	figure.transform = Transform3D(Basis(Vector3.UP, _helper.facing), _helper.at)
	var hold := 1 if step in [Step.GRAB, Step.TO_LIFT, Step.HANG, Step.SET_DOWN] else -1 if step in [Step.TO_PLACE, Step.UNHANG] else 0
	figure.pose(delta, _phase, walking, running, 0.0, 0.0, hold)


func _draw_held() -> void:
	for bin in _held:
		if bin.model == null:
			continue
		var pose: Transform3D
		match step:
			Step.GRAB:
				var delay := _stand_delay()
				var share := smoothstep(delay, delay + GRAB_S, _step_s)
				if bin.fall.is_finite():
					var stood := smoothstep(0.0, STAND_UP_S, _step_s)
					var upright := Transform3D(Basis(Vector3.UP, bin.yaw), bin.ground())
					pose = GarbageBins.lying(bin.fall, bin.is_big()).interpolate_with(upright, stood)
					pose = pose.interpolate_with(_pushed(bin, _helper.facing, _swing.y, share), share)
					bin.lid.transform = GarbageBins.lid_pose(bin.is_big(), 1.0 - stood)
					if bin.sack != null:
						bin.sack.visible = stood >= 1.0
					bin.model.global_transform = pose
					continue
				pose = _swung(bin, share, _swing.y)
			Step.TO_LIFT:
				pose = _pushed(bin, _helper.facing, _helper.facing, 1.0)
			Step.HANG:
				pose = _pushed(bin, _helper.facing, _helper.facing, 1.0).interpolate_with(_hung(bin), smoothstep(0.0, HANG_S, _step_s))
			Step.UNHANG:
				# They turn round, the bin stays as it is.
				var truck := _yaw_of(-_van.basis.z)
				pose = _hung(bin).interpolate_with(_pushed(bin, truck, truck, 1.0), smoothstep(0.0, HANG_S, _step_s))
			Step.TO_PLACE:
				pose = _pushed(bin, _helper.facing + PI, _helper.facing + PI, 1.0)
			Step.SET_DOWN:
				var share := smoothstep(0.0, GRAB_S, _step_s)
				pose = _swung(bin, 1.0 - share, _swing.x)
			_:
				pose = _hung(bin)
		bin.model.global_transform = pose
		var fallen := clampf((lifter - Facts.LID_FROM) / (Facts.LIFTER_TURN - Facts.LID_FROM), 0.0, 1.0) if step == Step.LIFT else 0.0
		var hinge := Facts.BIG_HINGE if bin.is_big() else Facts.SMALL_HINGE
		var turn := Basis(Vector3.RIGHT, -Facts.LID_TURN * fallen)
		bin.lid.transform = Transform3D(turn, hinge - turn * hinge)


# Between its own place at 0 and rolled along, `yaw` from the helper, at 1.
func _swung(bin: Bin, share: float, yaw: float) -> Transform3D:
	var held := _pushed(bin, _helper.facing, lerp_angle(bin.yaw, yaw, share), share)
	return bin.home().interpolate_with(held, smoothstep(0.0, 0.3, share))


# The bin `HOLD_M` from the helper in the direction `yaw`, its front turned to `front`, tipped by `share`.
func _pushed(bin: Bin, yaw: float, front: float, share: float) -> Transform3D:
	var basis_of := Basis(Vector3.UP, front)
	var place := _helper.at + Vector3(sin(yaw), 0.0, cos(yaw)) * lerpf(TAKE_M, HOLD_M, share)
	if _held.size() > 1:
		place -= basis_of.x * bin.slot
	place.y = _helper.at.y
	if bin.is_big():
		return Transform3D(basis_of, place)
	var tip := Basis(Vector3.RIGHT, -TILT * share)
	return Transform3D(basis_of, place) * Transform3D(tip, AXLE - tip * AXLE)


# Where the bin hangs as far as the lifter is up.
func _hung(bin: Bin) -> Transform3D:
	var at := Facts.BIG_HANGS if bin.is_big() else Vector3(bin.slot, Facts.SMALL_HANGS.y, Facts.SMALL_HANGS.z)
	var turn := Basis(Vector3.RIGHT, -lifter)
	return _van * Transform3D(turn, Facts.LIFTER_AXLE - turn * Facts.LIFTER_AXLE) * Transform3D(Basis(Vector3.UP, PI), at)


# The shed of the bins fetched, with a door that moves, in place of the one that stands there.
func _open_shed(delta: float, wide: bool) -> void:
	if _shed == null:
		if not wide:
			return
		var at := _held[0].shed
		bins.take(Vector3(at.x, at.y, at.z))
		_shed = GarbageBins.make(GarbageBins.Kind.SHED)
		add_child(_shed)
		_shed.global_transform = Transform3D(Basis(Vector3.UP, at.w), Vector3(at.x, at.y, at.z))
		_shed.set_meta("at", Vector3(at.x, at.y, at.z))
	_shed_open = move_toward(_shed_open, float(wide), delta / 0.9)
	var turn := Basis(Vector3.UP, -SHED_DOOR_TURN * smoothstep(0.0, 1.0, _shed_open))
	(_shed.find_child("shed_door*", true, false) as Node3D).transform = Transform3D(turn, Facts.SHED_HINGE - turn * Facts.SHED_HINGE)
	if _shed_open <= 0.0 and not wide:
		bins.take(_shed.get_meta("at"), false)
		_shed.queue_free()
		_shed = null


# --- At the waste station --------------------------------------------------------------------

func _tip(delta: float) -> void:
	if _tipping < 0.0:
		var there := cargo > 0 and tip_at.is_finite() and Vector2(tip_at.x - _van.origin.x, tip_at.z - _van.origin.z).length() < TIP_M
		if there and step == Step.IN_CAB and _stood_s > STAND_S and -_van.basis.z.dot(tip_nose) > NOSE:
			_tipping = 0.0
			_tipped = cargo
			_make_sacks()
		elif _sacks != null and _sacks.global_position.distance_to(_van.origin) > 60.0:
			_sacks.queue_free()
			_sacks = null
		return
	_tipping += delta
	var up := smoothstep(0.0, GATE_S, _tipping)
	var out := clampf((_tipping - GATE_S * 0.8) / TIP_S, 0.0, 1.0)
	var down := smoothstep(0.0, GATE_S, _tipping - GATE_S - TIP_S)
	tailgate = Facts.TAILGATE_TURN * (up - down)
	cargo = roundi(_tipped * (1.0 - out))
	_drop_sacks(maxf(_tipping - GATE_S * 0.8, 0.0))
	if down >= 1.0:
		tailgate = 0.0
		_finish_tipping()


func _finish_tipping() -> void:
	_tipping = -1.0
	cargo = 0
	emptied.emit(_tipped)


func _make_sacks() -> void:
	if _sacks == null:
		_sacks = MultiMeshInstance3D.new()
		var sack := SphereMesh.new()
		sack.radial_segments = 7
		sack.rings = 4
		sack.radius = 0.5
		sack.height = 1.0
		var skin := StandardMaterial3D.new()
		skin.vertex_color_use_as_albedo = true
		skin.vertex_color_is_srgb = false
		skin.roughness = 0.55
		sack.material = WindowMaterials.create(skin)
		_sacks.multimesh = MultiMesh.new()
		_sacks.multimesh.transform_format = MultiMesh.TRANSFORM_3D
		_sacks.multimesh.use_colors = true
		_sacks.multimesh.mesh = sack
		_sacks.multimesh.instance_count = SACKS
		add_child(_sacks)
	_sacks.global_transform = _van
	for i in SACKS:
		_sacks.multimesh.set_instance_color(i, SACK_COLOURS[hash(i * 7) % SACK_COLOURS.size()])
	_drop_sacks(0.0)


# Sack `i` slides out over the sill and falls on the heap behind the truck.
func _drop_sacks(time: float) -> void:
	var count := mini(ceili(float(SACKS) * _tipped / FULL) + 12, SACKS)
	_sacks.multimesh.visible_instance_count = count
	for i in count:
		var a := float(hash(i * 13) % 1000) / 1000.0
		var b := float(hash(i * 29 + 5) % 1000) / 1000.0
		var c := float(hash(i * 47 + 11) % 1000) / 1000.0
		var since := time - TIP_S * 0.85 * i / count
		var level := float(i) / count
		var rest := Vector3((a - 0.5) * lerpf(3.2, 1.2, level), 0.12 + 1.05 * level * (1.0 - absf(a - 0.5)), 5.0 + (b - 0.5) * lerpf(2.6, 1.0, level))
		var from := Vector3((a - 0.5) * 1.7, 1.25 + 0.9 * c, 2.6)
		var slide := clampf(since / 0.5, 0.0, 1.0)
		var fall := clampf((since - 0.5) / 0.45, 0.0, 1.0)
		var at := from.lerp(Vector3(from.x, 1.2, 4.0), slide).lerp(rest, fall)
		at.y = lerpf(1.2, rest.y, fall * fall) if fall > 0.0 else at.y
		var size := lerpf(0.34, 0.62, c) * float(since > 0.0)
		var turn := Basis.from_euler(Vector3(a * 6.0 + fall * 2.0, b * 6.0, c * 6.0))
		_sacks.multimesh.set_instance_transform(i, Transform3D(turn * Basis.from_scale(Vector3(size, size * 0.72, size * 0.9)), at))
