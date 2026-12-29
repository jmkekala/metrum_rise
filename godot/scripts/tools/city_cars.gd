# SPDX-License-Identifier: GPL-3.0-or-later

## The city's cars that the player's vehicle runs into (docs/vehicles.md "Cars give way to a knock"): they
## slide and turn by speed and weight, the driver stops, honks, steers back into the lane and drives on.
## The simulation keeps its own place for them; the frame draws them this far off it (shove_cars()). Two
## bodies in `in_the_way` hold the driver and those behind meanwhile. A parked car stays where it
## was pushed to (parked_cars.gd).
##
## Rust methods called: shove_cars(), drawn_car_at(). A frame costs the cars that were hit, a handful.
extends Node

const DriveGround := preload("res://scripts/tools/drive_ground.gd")
const DriveObstacles := preload("res://scripts/tools/drive_obstacles.gd")

## A driver honks, in a lorry or not.
signal honked(at: Vector3, heavy: bool)

enum State {SLIDING, WAITING, RETURNING}

const MOST := 8
# A car's weight by the box round it: 1.5 t for an estate, 15 t for a lorry.
const KG_M3 := 125.0
const HEAVY_KG := 6000.0
# How much of the speed between them springs back.
const SPRING := 0.15
# Tyres dragged sideways, wheels rolling free until the driver is on the brakes, and braked ones, m/s².
# A parked car stands in gear.
const ACROSS_MSS := 7.5
const ROLL_MSS := 0.6
const ALONG_MSS := 5.0
const BRAKE_AFTER_S := 0.45
# Where the axles are, as a share of the length from the middle.
const AXLES := 0.3
# The most that knocks add to the speed it had.
const FASTEST_MPS := 6.0
const FASTEST_SPIN := 2.6
# The body on its springs: how far it leans over the wheels as the tyres hold it back (rad per m/s²), how
# much a knock throws it, its beat (rad/s), how soon it calms down, and the most it leans.
const LEAN := 0.008
const LEAN_KNOCK := 0.05
const LEAN_BEAT := 9.5
const LEAN_CALMS := 0.24
const MOST_LEAN := 0.075
# Softer than this it only leans on the other.
const LEAST_MPS := 0.05
# A parked car goes no further than this from its place, and one of the traffic than this. It brakes this
# hard (m/s²) to have stopped by there.
const PARKED_M := 1.5
const FURTHEST_M := 10.0
const HARDEST_MSS := 8.0
const HONK_FROM_MPS := 1.0
const HONK_AFTER_S := 0.45
# The driver gathers themselves, and waits this long at most for the player to be out of the way.
const PAUSE_S := 1.8
const PATIENCE_S := 9.0
# Metres of driving in which most of the way back to the lane is made.
const BACK_M := 6.0
const STRAIGHT_M := 3.0
# Frames until the drawn frame answers for a car just hit.
const ANSWER_FRAMES := 12


class Car:
	# The render ID, or -1 for a parked one.
	var id := -1
	var size := Vector3.ZERO
	var state := State.SLIDING
	# Where it is drawn and turned.
	var at := Vector2.ZERO
	var yaw := 0.0
	var y := 0.0
	var velocity := Vector2.ZERO
	# What of it the knocks gave.
	var pushed := Vector2.ZERO
	var spin := 0.0
	# How long it has slid, and how the body leans to its right and forwards.
	var slid_s := 0.0
	var lean := Vector2.ZERO
	var lean_speed := Vector2.ZERO
	# Where the simulation has it, once told.
	var place := Vector3.INF
	var place_yaw := 0.0
	var wait_s := 0.0
	var honk_s := -1.0
	var unanswered := 0
	# A parked one's place as it was hit, to know its row by.
	var row := Vector3.INF

	func kg() -> float:
		return size.x * size.y * size.z * KG_M3

	# What turning it takes, for each kg.
	func inertia() -> float:
		return (size.x * size.x + size.y * size.y) / 12.0

	# Its drawn height: a leaning body does not press its wheels into the ground.
	func lift() -> float:
		return absf(lean.x) * size.y * 0.3 + absf(lean.y) * size.x * 0.15


var simulation_node: Node
var obstacles: DriveObstacles

var _parked: Node
var _cars: Array[Car] = []
var _player := Vector3.INF
var _player_half := Vector2.ZERO
var _asks := false
# The last question's cars and its answer.
var _asked := PackedInt64Array()
var _places := PackedFloat32Array()


func _init(simulation: Node, solid: DriveObstacles) -> void:
	name = "CityCars"
	simulation_node = simulation
	obstacles = solid


## The player's vehicle this frame, `half` long and wide; not finite while they drive none.
func watch(at: Vector3, half: Vector2, parked: Node) -> void:
	_player = at
	_player_half = half
	_parked = parked


## The player leaves: whoever was hit drives on.
func let_go() -> void:
	_player = Vector3.INF
	for car: Car in _cars.duplicate():
		car.state = State.RETURNING
		if car.id < 0:
			_cars.erase(car)


## Another city: nobody was hit there.
func forget() -> void:
	_cars.clear()
	_player = Vector3.INF
	_ask()


## Gives `shape` the speed of a car that slides already: the frame drawn lags behind what was done to it.
func correct(shape: DriveObstacles.Shape) -> void:
	var car := _met(shape, _id_of(shape))
	if car != null and car.state == State.SLIDING:
		shape.velocity = car.velocity


## The player's vehicle of `kg` meets `shape` at `point`, `into` m/s along `-normal`. Returns the share of the
## speed the player loses: 1 against something that does not move.
func knock(shape: DriveObstacles.Shape, point: Vector2, normal: Vector2, into: float, kg: float) -> float:
	var car := _car_of(shape)
	if car == null:
		return 1.0
	# Off its middle a knock turns it more and pushes it less.
	var arm := point - car.at
	var turning := arm.y * normal.x - arm.x * normal.y
	var mass := car.kg() / (1.0 + turning * turning / car.inertia())
	var share := mass / (mass + kg)
	var push := -normal * into * (1.0 + SPRING) * (1.0 - share) * mass / car.kg()
	if push.length() < LEAST_MPS:
		return share
	if car.id < 0 and _off(car).length() > PARKED_M and _off(car).dot(push) > 0.0:
		return 1.0
	if car.state != State.SLIDING:
		car.state = State.SLIDING
		car.velocity = shape.velocity
		car.pushed = Vector2.ZERO
		car.slid_s = 0.0
	var pushed := (car.pushed + push).limit_length(FASTEST_MPS)
	var gained := pushed - car.pushed
	car.velocity += gained
	car.pushed = pushed
	car.spin = clampf(car.spin + (arm.y * push.x - arm.x * push.y) / car.inertia(), -FASTEST_SPIN, FASTEST_SPIN)
	var ahead := Vector2(-sin(car.yaw), -cos(car.yaw))
	car.lean_speed += Vector2(gained.dot(Vector2(-ahead.y, ahead.x)), gained.dot(ahead)) * LEAN_KNOCK
	if car.id >= 0 and into > HONK_FROM_MPS and car.honk_s < 0.0 and car.wait_s <= 0.0:
		car.honk_s = HONK_AFTER_S
	car.wait_s = PAUSE_S
	return share


## `set_player_scene` rows: what stops the drivers who were hit, and their cars where they stand now.
func in_the_way() -> PackedFloat32Array:
	var out := PackedFloat32Array()
	for car in _cars:
		if car.id < 0 or car.state == State.RETURNING or not car.place.is_finite():
			continue
		# The driver brakes in the lane over the way that the car slides on.
		var ahead := Vector2(-sin(car.place_yaw), -cos(car.place_yaw))
		var brakes := maxf(car.velocity.dot(ahead), 0.0)
		ahead *= car.size.x * 0.5 + 1.0 + snappedf(brakes * brakes * 0.5 / ALONG_MSS, 0.5)
		out.append_array([car.place.x + ahead.x, car.place.y, car.place.z + ahead.y, car.place_yaw, 0.5, 0.5])
		if _off(car).length() > 0.8:
			out.append_array([snappedf(car.at.x, 0.25), car.place.y, snappedf(car.at.y, 0.25),
				snappedf(car.yaw, 0.1), car.size.x * 0.5, car.size.y * 0.5])
	return out


func _process(delta: float) -> void:
	if _cars.is_empty() and not _player.is_finite():
		if _asks:
			_ask()
		return
	_hear_places()
	for car: Car in _cars.duplicate():
		_go_on(car, minf(delta, 0.1))
	_ask()


# The car whose drawn outline `shape` is, met before or now; null for one that cannot be moved.
func _car_of(shape: DriveObstacles.Shape) -> Car:
	var id := _id_of(shape)
	var car := _met(shape, id)
	if car != null or _cars.size() >= MOST:
		return car
	car = Car.new()
	if shape.kind >= 0:
		if id < 0:
			return null
		car.id = id
	else:
		if not is_instance_valid(_parked) or not _parked.has_method("shove"):
			return null
		car.row = shape.place
		car.place = _parked.place_of(shape.place)
	car.size = shape.size
	car.at = shape.centre
	car.y = shape.place.y
	car.yaw = shape.yaw
	car.velocity = shape.velocity
	_cars.append(car)
	return car


# The render ID of a driving car, -1 for a parked one or none.
func _id_of(shape: DriveObstacles.Shape) -> int:
	if shape.kind < 0 or not simulation_node.has_method("drawn_car_at"):
		return -1
	return simulation_node.drawn_car_at(shape.place)


# One hit before. The drawn frame lags behind it, so a driving one is known by its ID alone.
func _met(shape: DriveObstacles.Shape, id: int) -> Car:
	for car in _cars:
		if car.id == id and (id >= 0 or (shape.kind < 0 and car.row.distance_to(shape.place) < 0.6)):
			return car
	return null


func _off(car: Car) -> Vector2:
	return car.at - Vector2(car.place.x, car.place.z) if car.place.is_finite() else Vector2.ZERO


# Says how far off each is drawn, and whom the cars are to be listed round.
func _ask() -> void:
	if not simulation_node.has_method("shove_cars"):
		return
	var ids := PackedInt64Array()
	var shoves := PackedFloat32Array()
	for car in _cars:
		if car.id < 0:
			continue
		var off := _off(car)
		ids.append(car.id)
		shoves.append_array([off.x, car.y + car.lift() - car.place.y if car.place.is_finite() else 0.0, off.y,
			angle_difference(car.place_yaw, car.yaw) if car.place.is_finite() else 0.0, car.lean.x, car.lean.y])
	_asks = not ids.is_empty() or _player.is_finite()
	_places = simulation_node.shove_cars(ids, shoves, _player)
	_asked = ids


# Where the simulation has them in the frame on screen.
func _hear_places() -> void:
	for car: Car in _cars.duplicate():
		if car.id < 0:
			continue
		var i := _asked.find(car.id) * 5
		if i < 0 or not is_finite(_places[i]):
			car.unanswered += 1
			if car.unanswered > ANSWER_FRAMES:
				# It has arrived, or left the view.
				_cars.erase(car)
			continue
		car.unanswered = 0
		var now := Vector3(_places[i], _places[i + 1], _places[i + 2])
		var yaw := atan2(-_places[i + 3], -_places[i + 4])
		if car.state == State.RETURNING and car.place.is_finite():
			_return(car, now, yaw)
		car.place = now
		car.place_yaw = yaw


func _go_on(car: Car, delta: float) -> void:
	if car.honk_s >= 0.0:
		car.honk_s -= delta
		if car.honk_s < 0.0:
			honked.emit(Vector3(car.at.x, car.y, car.at.y), car.kg() > HEAVY_KG)
	match car.state:
		State.SLIDING:
			_slide(car, delta)
		State.RETURNING:
			_lean(car, Vector2.ZERO, delta)
		State.WAITING:
			_lean(car, Vector2.ZERO, delta)
			car.wait_s -= delta
			if car.wait_s <= 0.0 and (_way_is_free(car) or car.wait_s < -PATIENCE_S):
				car.state = State.RETURNING


func _slide(car: Car, delta: float) -> void:
	var ahead := Vector2(-sin(car.yaw), -cos(car.yaw))
	var side := Vector2(-ahead.y, ahead.x)
	var was := Vector2(car.velocity.dot(side), car.velocity.dot(ahead))
	car.slid_s += delta
	var held := ALONG_MSS if car.id < 0 or car.slid_s > BRAKE_AFTER_S else ROLL_MSS
	var now := Vector2(was.x, move_toward(was.y, 0.0, held * delta))
	# Each axle's tyres stop their own end from going sideways, so a turning car swings round on the end
	# that holds and straightens up, and one pushed at an end does not glide away whole.
	var inertia := car.inertia()
	for end: float in [AXLES, -AXLES]:
		var from := end * car.size.x
		var slips := now.x - car.spin * from
		var stop := clampf(-slips / (1.0 + from * from / inertia), -ACROSS_MSS * 0.5 * delta, ACROSS_MSS * 0.5 * delta)
		now.x += stop
		car.spin -= stop * from / inertia
	car.velocity = ahead * now.y + side * now.x
	_lean(car, (was - now) / maxf(delta, 0.001) * LEAN, delta)
	car.at += car.velocity * delta
	car.yaw = wrapf(car.yaw + car.spin * delta, -PI, PI)
	_keep_clear(car)
	var off := _off(car)
	var most := PARKED_M if car.id < 0 else FURTHEST_M
	car.at -= off - off.limit_length(most)
	var out := car.velocity.dot(off.normalized())
	car.velocity -= off.normalized() * maxf(out - sqrt(2.0 * HARDEST_MSS * maxf(most - off.length(), 0.0)), 0.0)
	car.y = lerpf(car.y, DriveGround.height(simulation_node, car.at, car.y), 1.0 - exp(-14.0 * delta))
	var still := car.velocity.length() < 0.05 and absf(car.spin) < 0.02
	if car.id < 0:
		still = still and car.lean.length() < 0.002 and car.lean_speed.length() < 0.02
		if still:
			car.lean = Vector2.ZERO
		var to := Vector3(car.at.x, car.y + car.lift(), car.at.y)
		if not _parked.shove(car.row, to, car.yaw, car.lean):
			_cars.erase(car)
			return
		car.row = to
	if still:
		car.velocity = Vector2.ZERO
		car.spin = 0.0
		car.state = State.WAITING
		if car.id < 0:
			_cars.erase(car)


# The body swings on its springs about how far the tyres' pull leans it.
func _lean(car: Car, to: Vector2, delta: float) -> void:
	var left := delta
	while left > 0.0:
		var step := minf(left, 1.0 / 60.0)
		car.lean_speed += ((to - car.lean) * LEAN_BEAT * LEAN_BEAT - car.lean_speed * 2.0 * LEAN_CALMS * LEAN_BEAT) * step
		car.lean = (car.lean + car.lean_speed * step).limit_length(MOST_LEAN)
		left -= step


# Walls, poles and other cars stop a sliding car; it passes nothing on.
func _keep_clear(car: Car) -> void:
	var radius := car.size.y * 0.5
	var reach := maxf(car.size.x * 0.5 - radius, 0.0)
	var ahead := Vector2(-sin(car.yaw), -cos(car.yaw))
	obstacles.leave_out = car.at
	for end: float in [-1.0, 0.0, 1.0]:
		var contact := obstacles.hit(car.at + ahead * reach * end, radius, car.y)
		if contact.is_empty() or not contact.shape.sign_at.is_empty() or contact.shape.bin_home.is_finite():
			continue
		var normal: Vector2 = contact.normal
		car.at += normal * minf(contact.depth, 0.2)
		var into := car.velocity.dot(normal)
		if into < 0.0:
			car.velocity -= normal * into
			car.spin *= 0.5
	obstacles.leave_out = Vector2.INF


# Whether the player's vehicle is off the line back to the lane.
func _way_is_free(car: Car) -> bool:
	if not _player.is_finite() or not car.place.is_finite():
		return true
	var player := Vector2(_player.x, _player.z)
	var place := Vector2(car.place.x, car.place.z)
	var near := Geometry2D.get_closest_point_to_segment(player, car.at, place)
	return near.distance_to(player) > car.size.x * 0.5 + _player_half.y + 0.3


# The driver steers back as they drive: the way back is made by the metre, so a car that waits stands still.
func _return(car: Car, now: Vector3, yaw: float) -> void:
	var driven := Vector2(now.x - car.place.x, now.z - car.place.z)
	var metres := driven.length()
	var off := _off(car)
	var left := off * exp(-metres / maxf(BACK_M, off.length() * 2.0))
	left = left.move_toward(Vector2.ZERO, metres * 0.02)
	var was := car.at
	car.at = Vector2(now.x, now.z) + left
	# The nose goes where the car goes.
	var moved := car.at - was
	var wanted := atan2(-moved.x, -moved.y) if moved.length() > 0.02 and metres > 0.02 else yaw
	if absf(angle_difference(yaw, wanted)) > 1.0 or left.length() < 0.05:
		wanted = yaw
	car.yaw = lerp_angle(car.yaw, wanted, 1.0 - exp(-metres / STRAIGHT_M))
	car.y = lerpf(car.y, now.y, 1.0 - exp(-metres / STRAIGHT_M))
	if car.lean.length() < 0.004 and left.length() < 0.01 and absf(angle_difference(car.yaw, yaw)) < 0.01 and absf(car.y - now.y) < 0.01:
		_cars.erase(car)
