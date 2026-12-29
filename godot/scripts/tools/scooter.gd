# SPDX-License-Identifier: GPL-3.0-or-later

## The e-scooter the player rides (docs/vehicles.md "E-scooter"): how it rolls over the ground, the model
## (tools/scooter_model.py) and the rider's place on it. A view only, as the driven car. It reads no
## controls: drive_mode.gd steers it, puts the rider on and off, and tells the traffic where it is.
##
## Held, its boost takes it to 42 km/h on a road, and its handbrake locks the rear wheel, which slides out.
## It stands on springs: they give at kerbs, to the brake and to the rider's weight.
##
## What it feels comes from the ground under its front wheel, read every few centimetres: a lowered
## kerb is a slope, a full one a bump that slows it a little and a higher one a wall. A full kerb met too
## fast, or something solid, throws the rider off (scooter_fall.gd); a hop clears the kerb.
##
## Rust methods called: get_drive_ground(), get_camera_water_surface_at()
extends Node3D

const DriveGround := preload("res://scripts/tools/drive_ground.gd")
const DriveObstacles := preload("res://scripts/tools/drive_obstacles.gd")
const WalkerFigure := preload("res://scripts/tools/walker_figure.gd")
const WindowMaterials := preload("res://scripts/renderers/window_materials.gd")
const ScooterFall := preload("res://scripts/tools/scooter_fall.gd")
const SceneLighting := preload("res://scripts/core/scene_lighting.gd")

const MODEL := "res://assets/models/scooter/skuut.glb"
## Its width and length on the ground, standing.
const SIZE_M := Vector2(0.5, 1.2)

## 25 km/h, the most one of these may do in Finland.
const TOP_MPS := 25.0 / 3.6
const BOOST_MPS := 42.0 / 3.6
const ACCELERATION := 2.6
const BOOST_ACCELERATION := 4.2
const BRAKING := 5.5
const COASTING := 0.7
# Pushed backwards with a foot.
const BACK_MPS := 0.9
# The pace it keeps on soft ground, m/s (get_drive_ground); elsewhere off the road SOFTEST.
const GROUND_MPS: Dictionary[String, float] = {
	"road": TOP_MPS, "yard": 4.6, "kept_lawn": 4.4, "verge": 4.2, "lawn": 4.0, "meadow": 2.8, "beach": 2.0}
const SOFTEST_MPS := 1.6
const SOFT_DRAG := 2.0
# How much faster than there the boost goes off the road.
const SOFT_BOOST := 1.35
# The share of its pace lost for each metre risen per metre, and the least it keeps.
const CLIMB_COST := 2.6
const LEAST_CLIMB := 0.35

const TIGHTEST_M := 1.2
# The sideways acceleration it takes in a bend.
const BEND_GRIP := 5.5
const TURN_RATE := 7.0
# With the rear wheel locked: how fast it comes round, how far out it goes, how soon the way it goes
# follows, held and let go, 1/s, and what it costs, m/s².
const SLIDE_RATE := 2.7
const SLIDE_MOST := 1.4
const SLIDE_GRIP := Vector2(1.1, 5.0)
const SLIDE_DRAG := 3.4
const SLIDE_FROM_MPS := Vector2(1.2, 2.6)

const BASE_M := 0.93
const AXLE_M := BASE_M * 0.5
const WHEEL_M := 0.135
const RADIUS_M := 0.3
# The ground is read this often under the wheels.
const MOVE_M := 0.06
# Steeper than this is a kerb, not a slope: a roadside ditch's bank rises 0.8, a kerb's face over 2 in
# one move.
const STEEP := 1.3
# Up to here a kerb is not felt; over the most it is a wall.
const KERB_FELT_M := 0.045
const KERB_MOST_M := 0.21
# How much of its pace each metre of a kerb over the felt part costs (exponential), and how soon, 1/s.
const KERB_COST := 4.5
const COST_RATE := 7.0
# A kerb from this high throws the rider off above the first pace met squarely and the second met askew,
# by how far off the way it goes the ground is still flat.
const TRIP_M := 0.07
const TRIP_MPS := Vector2(4.4, 2.6)
const ASKEW := 0.85
# So does something solid met this fast, and a sign, which falls.
const CRASH_MPS := 3.6
const SIGN_CRASH_MPS := 1.8
# A hop: how high for a tap and held for a whole `HOP_FULL_S`, and how far the rider crouches for it and
# tucks the knees in the air.
const HOP_M := Vector2(0.15, 0.55)
const HOP_FULL_S := 1.0
const CROUCH_M := 0.21
const TUCK_M := 0.13
const NOSE_UP := 0.07
const WADE_M := 0.3
const FALL_M := 0.4
const GRAVITY := 9.81
const SETTLE_RATE := 24.0
# The knees' spring after a jolt.
const KNEE_SPRING := 130.0
const KNEE_DAMPING := 13.0
const KNEE_MOST_M := 0.14

# The springs at each end: how far they give, what a pull of 1 m/s² and all of the rider's weight press
# them, metres, and how high soft ground is uneven under them, by the pace it allows.
const SPRING := 170.0
const SPRING_DAMPING := 9.0
const SPRING_MOST_M := 0.032
const PULL_DIP_M := 0.0035
const WEIGHT_DIP_M := 0.012
const UNEVEN_M := 0.012
# How fast the rider's weight moves, 1/s, and how much of it a pull of 1 m/s² takes along.
const WEIGHT_RATE := 6.0
const PULL_WEIGHT := 0.09

const FOLDED := deg_to_rad(88.0)
const PARKED_LEAN := 0.09
# On its side, resting on the deck's edge and an end of the bars.
const LYING := 1.33
const LYING_M := 0.06
const LAMP_IN_STEER := Vector3(0.0, 0.60, 0.07)

## A kerb gone over, up or down, or a landing, so high.
signal kerb(height_m: float)
## The rider is thrown off; `by_sign` when it was a sign, which falls too.
signal fell(by_sign: bool)
## A sign fell and the rider did not.
signal fell_sign

var simulation_node: Node
var obstacles: DriveObstacles

var at := Vector3.ZERO
## The way it points, 0 is -Z and left turns positive.
var heading := 0.0
## Along the heading, m/s; backwards below zero.
var speed := 0.0
## How far the wheels have turned, radians.
var rolled := 0.0
## How far the rider's knees give after a jolt, metres.
var knees := 0.0
var is_ridden := false
## How far the rider leans forward, -1 (back) to 1.
var weight := 0.0
## How far the rear has slid out: the way it points less the way it goes, radians.
var slide := 0.0

var _turning := 0.0
var _pitch := 0.0
var _grade := 0.0
var _front_y := 0.0
var _rear_y := 0.0
var _kerb := 0.0
var _knee_speed := 0.0
# Up through the air, m/s.
var _rise := 0.0
var _airborne := false
var _charge := 0.0
var _crouch := 0.0
var _hop_was_held := false
# What the kerbs behind it have yet to cost, as the exponent.
var _cost := 0.0
var _fall: ScooterFall
var _is_down := false
var _down_side := 1.0
var _delta := 0.0
# Of the front and the rear: how far the springs are pressed, how fast, the wheels' height and its rate.
var _dips := Vector2.ZERO
var _dip_speeds := Vector2.ZERO
var _wheel_ys := Vector2.ZERO
var _wheel_speeds := Vector2.ZERO
var _soft := 0.0
var _locked := false
var _rear_rolled := 0.0
var _root := Node3D.new()
var _steer: Node3D
var _steer_rest := Basis.IDENTITY
var _wheels: Array[Node3D] = []
var _wheel_rests: Array[Transform3D] = []
var _stand: Node3D
var _lamp: SpotLight3D


func _init(simulation: Node, solid: DriveObstacles) -> void:
	name = "Scooter"
	simulation_node = simulation
	obstacles = solid
	visible = false
	add_child(_root)
	_fall = ScooterFall.new(simulation, solid)


## Stands it at `where`, pointing to `yaw`, with someone about to ride it.
func begin(where: Vector3, yaw: float) -> void:
	_build()
	at = where
	heading = yaw
	speed = 0.0
	knees = 0.0
	_knee_speed = 0.0
	_turning = 0.0
	_rest()
	_feel_wheels(at.y)
	at.y = (_front_y + _rear_y) * 0.5
	_pitch = atan2(_front_y - _rear_y, BASE_M)
	slide = 0.0
	weight = 0.0
	_locked = false
	_dips = Vector2.ZERO
	_dip_speeds = Vector2.ZERO
	_wheel_speeds = Vector2.ZERO
	_wheel_ys = _wheels_now()
	is_ridden = true
	visible = true
	_draw()


## Leaves it on its stand.
func park() -> void:
	is_ridden = false
	speed = 0.0
	_turning = 0.0
	_rest()
	knees = 0.0
	slide = 0.0
	weight = 0.0
	_dips = Vector2.ZERO
	_draw()


func _rest() -> void:
	_rise = 0.0
	_airborne = false
	_charge = 0.0
	_crouch = 0.0
	_hop_was_held = false
	_cost = 0.0
	_is_down = false


## Whether its rider was thrown off and is not back on it yet.
func is_down() -> bool:
	return _is_down


## Whether both wheels are off the ground.
func is_airborne() -> bool:
	return _airborne


## One step: `pedal` 1 goes and -1 brakes, then pushes back; `turn` 1 is full left; `leaning` 1 puts the
## rider's weight forward and -1 back; `hop` crouches while held and hops when let go. A ground height per wheel and the obstacles near it for every
## `MOVE_M` it goes.
func advance(delta: float, pedal: float, turn: float, leaning := 0.0, handbrake := false, boost := false,
		hop := false) -> void:
	_delta = delta
	obstacles.see_cars(at, delta)
	obstacles.follow(Vector2(at.x, at.z), _way() * speed)
	if _is_down:
		_lie(delta)
		return
	_hop(delta, hop)
	var before := speed
	if _airborne:
		# Nothing to push on or to brake with.
		turn *= 0.35
	else:
		_pace(delta, pedal, boost)
		_slip(delta, turn, handbrake)
	var paid := _cost * (1.0 - exp(-COST_RATE * delta))
	_cost -= paid
	speed *= exp(-paid)
	var pull := clampf((speed - before) / maxf(delta, 0.001), -BRAKING, BRAKING)
	weight = lerpf(weight, clampf(leaning + pull * PULL_WEIGHT, -1.0, 1.0), 1.0 - exp(-WEIGHT_RATE * delta))
	var tightest := minf(absf(speed) / TIGHTEST_M, BEND_GRIP / maxf(absf(speed), 0.5))
	_turning = lerpf(_turning, turn * tightest * signf(speed), 1.0 - exp(-TURN_RATE * delta))
	heading = wrapf(heading + _turning * delta, -PI, PI)
	_roll(speed * delta)
	_settle(delta)
	_spring(delta, pull)
	_draw()


## How far it leans into a bend, left positive.
func lean() -> float:
	return atan(speed * _turning / GRAVITY) + slide * 0.22


## Puts `figure` on it with the hands on the bars.
func seat(figure: WalkerFigure) -> void:
	figure.blow(absf(speed))
	if _is_down:
		var upright := Transform3D(Basis(Vector3.UP, heading + PI), at)
		_fall.place(figure, upright, _delta, func() -> void: figure.ride(_steer.transform, 0.0))
		return
	figure.global_transform = _root.global_transform
	figure.ride(_steer.transform, clampf(knees + _crouch, 0.0, CROUCH_M + 0.04), weight)


func _ahead() -> Vector2:
	return Vector2(-sin(heading), -cos(heading))


# The way it goes.
func _way() -> Vector2:
	return Vector2(-sin(heading - slide), -cos(heading - slide))


# Crouches while `held`, and off the ground when let go.
func _hop(delta: float, held: bool) -> void:
	if held and not _airborne:
		_charge = minf(_charge + delta / HOP_FULL_S, 1.0)
	elif _hop_was_held and not held:
		if not _airborne:
			_rise = sqrt(2.0 * GRAVITY * lerpf(HOP_M.x, HOP_M.y, _charge))
			_airborne = true
		_charge = 0.0
	_hop_was_held = held
	var wanted := TUCK_M if _airborne else CROUCH_M * sqrt(_charge)
	# Straightens as it leaves, then pulls the scooter up under them, and lands on straighter legs.
	if _airborne:
		wanted *= smoothstep(-2.6, 0.4, _rise)
	_crouch = lerpf(_crouch, wanted, 1.0 - exp(-14.0 * delta))


## Somebody was run into at `mps`: from CRASH_MPS on the rider flies off too.
func run_into(mps: float, way: Vector2) -> void:
	if _is_down or _airborne:
		return
	if mps > CRASH_MPS:
		_crash(way)
	else:
		_jolt(0.12)
		speed *= 0.45


# Throws the rider off, on along `way`.
func _crash(way: Vector2, by_sign := false) -> void:
	_down_side = -1.0 if _turning < 0.0 else 1.0
	_fall.begin(at, way, speed)
	speed *= 0.35
	_airborne = false
	_rise = 0.0
	_cost = 0.0
	_kerb = 0.0
	_charge = 0.0
	_is_down = true
	fell.emit(by_sign)


# On its side: it slides to a stop, and is ridden again once they are back.
func _lie(delta: float) -> void:
	speed = move_toward(speed, 0.0, 6.0 * delta)
	slide = 0.0
	weight = lerpf(weight, 0.0, 1.0 - exp(-WEIGHT_RATE * delta))
	_turning = 0.0
	_crouch = 0.0
	_locked = false
	if speed > 0.0:
		var step := _way() * speed * delta
		var from := Vector2(at.x, at.z)
		var up := _ground(from + step + _way() * AXLE_M * signf(speed), at.y) - at.y
		if up < KERB_MOST_M and _is_free(from, step) and obstacles.hit(from + step, RADIUS_M, at.y).is_empty():
			at.x += step.x
			at.z += step.y
	if _fall.advance(delta):
		_is_down = false
		speed = 0.0
	_settle(delta)
	_spring(delta, 0.0)
	_draw()


# The locked rear wheel swings out the way the bars point, and it goes on the way it went until the tyre
# grips again.
func _slip(delta: float, turn: float, handbrake: bool) -> void:
	_locked = handbrake and absf(speed) > 0.05
	if _locked:
		var out := turn * SLIDE_RATE * smoothstep(SLIDE_FROM_MPS.x, SLIDE_FROM_MPS.y, speed) * delta
		heading = wrapf(heading + out, -PI, PI)
		slide = clampf(slide + out, -SLIDE_MOST, SLIDE_MOST)
		speed = move_toward(speed, 0.0, SLIDE_DRAG * delta)
	slide *= exp(-(SLIDE_GRIP.x if _locked else SLIDE_GRIP.y) * delta)
	if absf(slide) < 0.002 or speed < 0.3:
		slide = 0.0
	speed *= 1.0 - minf(sin(absf(slide)) * 0.8 * delta, 1.0)


func _pace(delta: float, pedal: float, boost: bool) -> void:
	var ground := "road"
	if simulation_node.has_method("get_drive_ground"):
		ground = simulation_node.get_drive_ground(at)
		# The soil is named for the forest it would carry, in the open too.
		if ground.ends_with("_forest") and not obstacles.in_stand(Vector2(at.x, at.z)):
			ground = "meadow"
	var most: float = GROUND_MPS.get(ground, SOFTEST_MPS)
	_soft = 1.0 - minf(most / TOP_MPS, 1.0)
	if boost:
		most = BOOST_MPS if ground == "road" else most * SOFT_BOOST
	most *= clampf(1.0 - CLIMB_COST * _grade, LEAST_CLIMB, 1.0)
	if pedal > 0.0:
		var wanted := most * pedal
		if speed < wanted:
			# Softly near its top.
			speed = minf(speed + (BOOST_ACCELERATION if boost else ACCELERATION) * clampf((most - speed) * 0.8, 0.15, 1.0) * delta, wanted)
	elif pedal < 0.0:
		speed = move_toward(speed, 0.0, -pedal * BRAKING * delta) if speed > 0.0 \
			else maxf(speed - ACCELERATION * delta, pedal * BACK_MPS)
	else:
		speed = move_toward(speed, 0.0, COASTING * delta)
	if speed > most:
		speed = maxf(speed - (SOFT_DRAG + (speed - most) * 1.5) * delta, most)


# Along the heading in short moves, over kerbs and round what is solid.
func _roll(way: float) -> void:
	var moves := maxi(ceili(absf(way) / MOVE_M), 1)
	for i in moves:
		var part := way / moves
		if is_zero_approx(part) or signf(part) != signf(speed):
			_push_out()
			return
		var from := Vector2(at.x, at.z)
		var step := _way() * part
		if not _is_free(from, step):
			_stop_at(1.0)
			return
		var lead := from + step + _way() * AXLE_M * signf(part)
		var was := _front_y if part > 0.0 else _rear_y
		if _airborne:
			was = maxf(at.y, was)
		var y := _ground(lead, was)
		var rise := y - was
		if rise > absf(part) * STEEP:
			var before := maxf(_kerb - KERB_FELT_M, 0.0)
			_kerb += rise
			if _kerb > TRIP_M and absf(speed) > _trip_mps(lead, was):
				_crash(_way() * signf(part))
				return
			if _kerb > KERB_MOST_M:
				_kerb = 0.0
				_stop_at(0.8)
				return
			_cost += KERB_COST * (maxf(_kerb - KERB_FELT_M, 0.0) - before)
		else:
			if _kerb > KERB_FELT_M:
				_jolt(_kerb)
				kerb.emit(_kerb)
			_kerb = 0.0
			if rise < -KERB_FELT_M and not _airborne:
				_jolt(-rise)
				kerb.emit(-rise)
		at.x += step.x
		at.z += step.y
		rolled = fposmod(rolled + part / WHEEL_M, TAU)
		if not _locked:
			_rear_rolled = fposmod(_rear_rolled + part / WHEEL_M, TAU)
		_feel_wheels(maxf(at.y, y))
		_push_out()
		if _is_down:
			return


# The pace over which the kerb under `lead`, up from `low`, throws the rider off: less when it is met
# askew, where the ground a little to one side is still flat.
func _trip_mps(lead: Vector2, low: float) -> float:
	for turned: float in [ASKEW, -ASKEW]:
		if _ground(lead + _way().rotated(turned) * 0.22, low + KERB_MOST_M) < low + KERB_FELT_M:
			return TRIP_MPS.y
	return TRIP_MPS.x


# Out of what it runs into; straight into it, it stops.
func _push_out() -> void:
	for push in 3:
		var here := Vector2(at.x, at.z)
		var contact := obstacles.hit(here, RADIUS_M, at.y)
		if contact.is_empty():
			return
		if not contact.shape.sign_at.is_empty():
			var fast := absf(speed) > SIGN_CRASH_MPS
			var way := _way() * signf(speed)
			if fast:
				# It falls to its own side and they go past it on the other, the scooter too.
				var right := Vector2(-way.y, way.x)
				var side := -1.0 if right.dot(contact.normal) > 0.0 else 1.0
				obstacles.knock_over(contact.shape, right * side + way * 0.35)
				_crash((way - right * side * 0.35).normalized(), true)
				_down_side = side * signf(speed)
				return
			obstacles.knock_over(contact.shape, way if absf(speed) > 0.5 else -contact.normal)
			fell_sign.emit()
			continue
		var into := -_way().dot(contact.normal) * signf(speed)
		if into * absf(speed) > CRASH_MPS and into > 0.6:
			at.x += contact.normal.x * contact.depth
			at.z += contact.normal.y * contact.depth
			_crash(_way() * signf(speed))
			speed = 0.0
			return
		if into > 0.0:
			if into > 0.5 and absf(speed) > 1.5:
				_jolt(0.12)
			speed *= 1.0 - into
		var out: Vector2 = contact.normal * (contact.depth + 0.001)
		at.x += out.x
		at.z += out.y


func _stop_at(strength: float) -> void:
	if absf(speed) > 1.0:
		_jolt(0.14 * strength)
	speed = 0.0


func _is_free(from: Vector2, step: Vector2) -> bool:
	if DriveGround.leaves_map(simulation_node, from + step, step):
		return false
	var lead := from + step + step.normalized() * AXLE_M
	if is_nan(simulation_node.get_surface_below(lead, at.y + DriveGround.STEP_UP_M)):
		# In the rock already: any way out will do.
		return is_nan(simulation_node.get_surface_below(from, at.y + DriveGround.STEP_UP_M))
	return _depth(lead) <= WADE_M or _depth(from) > WADE_M


func _depth(point: Vector2) -> float:
	var water: float = simulation_node.get_camera_water_surface_at(point)
	return water - _ground(point, at.y) if is_finite(water) else 0.0


func _ground(point: Vector2, from_y: float) -> float:
	return DriveGround.height(simulation_node, point, from_y)


func _feel_wheels(from_y: float) -> void:
	var here := Vector2(at.x, at.z)
	_front_y = _ground(here + _ahead() * AXLE_M, from_y)
	_rear_y = _ground(here - _ahead() * AXLE_M, from_y)


func _jolt(height: float) -> void:
	_knee_speed += minf(height, KERB_MOST_M) * 9.0


# On its wheels, or through the air to them.
func _settle(delta: float) -> void:
	_feel_wheels(at.y)
	var floor_y := (_front_y + _rear_y) * 0.5
	if not _airborne and floor_y < at.y - FALL_M:
		_airborne = true
		_rise = 0.0
	if _airborne:
		_rise -= GRAVITY * delta
		at.y += _rise * delta
		if at.y <= floor_y:
			at.y = floor_y
			if _rise <= 0.0:
				_airborne = false
				_jolt(-_rise * 0.04)
				kerb.emit(minf(-_rise * 0.05, KERB_MOST_M))
				_rise = 0.0
	else:
		at.y = lerpf(at.y, floor_y, 1.0 - exp(-SETTLE_RATE * delta))
	# The nose up as it leaves the ground, and down again to land.
	var slope: float = clampf(_rise * NOSE_UP, -0.12, 0.2) if _airborne else clampf((_front_y - _rear_y) / BASE_M, -0.6, 0.6)
	_pitch = lerpf(_pitch, atan(slope), 1.0 - exp(-SETTLE_RATE * delta))
	# A hill, not the kerb under one wheel.
	if not _airborne:
		_grade = lerpf(_grade, slope, 1.0 - exp(-2.5 * delta))
	var left := delta
	while left > 0.0:
		var step := minf(left, 0.02)
		_knee_speed -= (knees * KNEE_SPRING + _knee_speed * KNEE_DAMPING) * step
		knees = clampf(knees + _knee_speed * step, 0.0, KNEE_MOST_M)
		left -= step


# The wheels' heights, the front's and the rear's.
func _wheels_now() -> Vector2:
	var up := sin(_pitch) * AXLE_M
	# Lawns and forest floors are never even.
	var along := Vector2(at.x + at.z, at.x - at.z)
	var uneven := Vector2(sin(along.x * 4.1) + sin(along.y * 5.3), sin(along.x * 4.7 + 1.9) + sin(along.y * 3.9 + 0.8)) \
		* 0.5 * UNEVEN_M * (0.0 if _airborne else _soft)
	return Vector2(at.y + up, at.y - up) + uneven


# What it stands on follows the wheels a moment later, and swings.
func _spring(delta: float, pull: float) -> void:
	if delta <= 0.0:
		return
	var now := _wheels_now()
	var speeds := (now - _wheel_ys) / delta
	_dip_speeds += (speeds - _wheel_speeds).limit_length(1.2)
	_wheel_ys = now
	_wheel_speeds = speeds
	var press := weight * WEIGHT_DIP_M - pull * PULL_DIP_M
	var rest := Vector2(press, -press)
	var left := delta
	while left > 0.0:
		var step := minf(left, 0.01)
		_dip_speeds -= ((_dips - rest) * SPRING + _dip_speeds * SPRING_DAMPING) * step
		_dips += _dip_speeds * step
		left -= step
	var held := _dips.clampf(-SPRING_MOST_M, SPRING_MOST_M)
	for end in 2:
		if held[end] != _dips[end]:
			_dip_speeds[end] = 0.0
	_dips = held


func _draw() -> void:
	# The model faces +Z.
	var roll := -lean() if is_ridden else -PARKED_LEAN
	var lying := _fall.lying() if _is_down else 0.0
	roll = lerpf(roll, LYING * _down_side, lying)
	var pitch := _pitch - (_dips.x - _dips.y) / BASE_M
	_root.transform = Transform3D(Basis(Vector3.UP, heading + PI) * Basis(Vector3.RIGHT, -pitch)
		* Basis(Vector3.BACK, roll), at + Vector3.UP * (lying * LYING_M - (_dips.x + _dips.y) * 0.5))
	# Into the slide, as a rider holds them.
	var bars := atan(_turning * BASE_M / maxf(absf(speed), 0.8)) * signf(speed) - slide * 0.6 if is_ridden else 0.35
	_steer.basis = _steer_rest * Basis(Vector3.UP, clampf(bars, -0.7, 0.7))
	for i in _wheels.size():
		_wheels[i].transform = Transform3D(_wheel_rests[i].basis * Basis(Vector3.RIGHT, rolled if i == 0 else _rear_rolled),
			_wheel_rests[i].origin + Vector3.UP * _dips[i])
	_stand.basis = Basis(Vector3.RIGHT, FOLDED if is_ridden else 0.0)
	_lamp.visible = is_ridden and SceneLighting.current_sun_elevation_deg < 2.0


func _build() -> void:
	if _steer != null:
		return
	var model: Node3D = (load(MODEL) as PackedScene).instantiate()
	_root.add_child(model)
	for part: MeshInstance3D in model.find_children("*", "MeshInstance3D", true, false):
		var paint: BaseMaterial3D = part.mesh.surface_get_material(0)
		paint.vertex_color_use_as_albedo = true
		part.set_surface_override_material(0, WindowMaterials.create(paint))
	_steer = model.find_child("steer", true, false)
	_steer_rest = _steer.basis
	_stand = model.find_child("stand", true, false)
	for wheel: String in ["wheel_front", "wheel_rear"]:
		_wheels.append(model.find_child(wheel, true, false))
		_wheel_rests.append(_wheels[-1].transform)
	_lamp = SpotLight3D.new()
	_lamp.position = LAMP_IN_STEER
	_lamp.basis = Basis.looking_at(Vector3(0.0, -0.16, 1.0))
	_lamp.light_color = Color(1.0, 0.97, 0.90)
	_lamp.light_energy = 9.0
	_lamp.light_volumetric_fog_energy = 0.0
	_lamp.spot_range = 16.0
	_lamp.spot_angle = 28.0
	_lamp.shadow_enabled = false
	_steer.add_child(_lamp)
