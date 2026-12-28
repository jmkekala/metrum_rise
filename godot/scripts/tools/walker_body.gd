# SPDX-License-Identifier: GPL-3.0-or-later

## Someone on foot outside the simulation (docs/vehicles.md "On foot"): a figure
## (walker_figure.gd) that goes where `advance` is told, over the ground, round what is solid, its legs in time
## with the ground it covers. It reads no controls: on_foot.gd steers the player's, and anyone else
## can be steered the same way.
extends Node3D

const DriveGround := preload("res://scripts/tools/drive_ground.gd")
const DriveObstacles := preload("res://scripts/tools/drive_obstacles.gd")
const WalkerFigure := preload("res://scripts/tools/walker_figure.gd")

## Who can be walked with: the name in the menu, the figure, the one in what they wear `afloat`, and whether
## they `wave`, an arm up.
const PEOPLE: Array[Dictionary] = [
	{"name": "Man", "figure": "man", "afloat": "rider"},
	{"name": "Woman", "figure": "woman"},
	{"name": "Police officer", "figure": "officer", "waves": true}]

const WALK_MPS := 1.8
const JOG_MPS := 5.2
# How fast the pace and the way follow the stick, 1/s.
const PACE_RATE := 9.0
const TURN_RATE := 11.0
const RADIUS_M := 0.28
# Checked in moves this short, so a jog passes through nothing thin.
const MOVE_M := 0.15
# The ground is felt this far ahead; a rise over that is a wall, not a step.
const AHEAD_M := 0.3
const WALL_M := 0.55
# Uphill costs pace: the share lost for each metre risen per metre, and the least kept.
const CLIMB_COST := 0.7
const LEAST_CLIMB := 0.35
# Water up to here is waded, slower the deeper; from there to FLOAT_M it lifts them off their feet, and they swim.
const WADE_M := 0.75
const FLOAT_M := WalkerFigure.AFLOAT_M
## Swimming easily, and hard.
const SWIM_MPS := 1.2
const SWIM_HARD_MPS := 2.0
# Strokes a second treading water, easily and hard, and how fast they take to the water and lie down in it, 1/s.
const STROKES := Vector3(0.45, 0.62, 0.95)
const FLOAT_RATE := 5.0
const LIE_RATE := 2.5
const FALL_M := 0.4
const SETTLE_RATE := 16.0
const GRAVITY := 9.81
# Higher over the ground than this they are on a building.
const ON_ROOF_M := 2.0
# A deck this low, as a helipad's, is stood on from the ground.
const LOW_DECK_M := 0.2
# The least share of the whole walk in the poses of someone who moves: a slow walk has short strides.
const SLOW_REACH := 0.32
const REACH_RATE := 9.0
# The paces between which the run takes over.
const RUN_FROM_MPS := 2.0
const RUN_FULL_MPS := 3.6

const WalkerSounds := preload("res://scripts/audio/walker_sounds.gd")
const STEP_HEARD_M := 12.0
# The arm goes up and comes down over this long.
const WAVE_S := 0.9

## A stroke in the water, at the surface.
signal stroked(at: Vector2)
## Another figure of theirs was made.
signal figure_made(figure: WalkerFigure)

var simulation_node: Node
var obstacles: DriveObstacles

var at := Vector3.ZERO
## The way they face, 0 is -Z and left turns positive, and how they go, m/s.
var heading := 0.0
var velocity := Vector2.ZERO
var phase := 0.0
## The share of the whole walk in the poses, 0 stands.
var reach := 0.0
## The share of the run in the poses.
var running := 0.0
## How far an arm is up, 0 to 1.
var arm := 0.0
var person := 0
## The share of swimming in the poses, and of that how far they lie forward.
var afloat := 0.0
## How far a storm's swell lifts the water where they are, metres.
var lifted := 0.0
var lying := 0.0
var stroke := 0.0

var _fall := 0.0
var _wave_s := 0.0
var _figure: WalkerFigure
var _figures: Dictionary[String, WalkerFigure] = {}
var _outfit := "figure"


func _init(simulation: Node, solid: DriveObstacles) -> void:
	simulation_node = simulation
	obstacles = solid


## Stands `who` at `where`, facing `yaw`.
func stand(where: Vector3, yaw: float, who: int) -> void:
	at = where
	at.y = _floor(_flat(at), at.y)
	heading = yaw
	velocity = Vector2.ZERO
	reach = 0.0
	running = 0.0
	_fall = 0.0
	afloat = _deep(_water_depth(_flat(at)))
	lying = 0.0
	become(who)


## How they look, for what moves them while they do not walk.
func figure() -> WalkerFigure:
	return _figure


## Changes who walks, where they stand.
func become(who: int) -> void:
	person = who
	_outfit = "figure"
	_show()


## Puts on what this person wears `afloat`, if they have it, or their own clothes again.
func dress(afloat: bool) -> void:
	var outfit := "afloat" if afloat and PEOPLE[person].has("afloat") else "figure"
	if outfit != _outfit:
		_outfit = outfit
		_show()


func _show() -> void:
	var which: String = PEOPLE[person][_outfit]
	if not _figures.has(which):
		_figures[which] = WalkerFigure.new(which)
		add_child(_figures[which])
		figure_made.emit(_figures[which])
	_figure = _figures[which]
	for other in _figures:
		_figures[other].visible = other == which
	_draw(0.0)


## Puts an arm up, if this person does and is done with the last time.
func wave() -> void:
	if _wave_s <= 0.0 and PEOPLE[person].get("waves", false):
		_wave_s = WAVE_S


## One step towards `way`, up to 1 long, at a share of `pace` m/s. O(1) ground reads and the
## obstacles in the squares round the walker, which the caller keeps read (`obstacles.follow`).
func advance(delta: float, way: Vector2, pace: float) -> void:
	var depth := _water_depth(_flat(at))
	if depth > 0.0:
		pace = lerpf(pace, SWIM_HARD_MPS if pace > WALK_MPS else SWIM_MPS, minf(depth / WADE_M, 1.0))
	afloat = move_toward(afloat, _deep(depth), FLOAT_RATE * delta)
	pace *= clampf(1.0 - CLIMB_COST * _climb(way), LEAST_CLIMB, 1.0)
	velocity = velocity.lerp(way * pace, 1.0 - exp(-PACE_RATE * delta))
	if way == Vector2.ZERO and velocity.length() < 0.08:
		velocity = Vector2.ZERO
	if way != Vector2.ZERO:
		heading = lerp_angle(heading, atan2(-way.x, -way.y), 1.0 - exp(-TURN_RATE * delta))
	var before := _flat(at)
	_move(velocity * delta)
	_settle(delta)
	_step(delta, _flat(at).distance_to(before))
	_wave_s = maxf(_wave_s - delta, 0.0)
	_draw(delta)


# Along `step` in short moves, past what is in the way.
func _move(step: Vector2) -> void:
	var moves := maxi(ceili(step.length() / MOVE_M), 1)
	var on_steps := DriveGround.walked(simulation_node, _flat(at), at.y).y > 0.0
	for i in moves:
		var from := _flat(at)
		var depth := _water_depth(from)
		var part := step / moves
		if part.is_zero_approx():
			part = Vector2.ZERO
		else:
			part = DriveGround.way_past(part, func(way: Vector2) -> bool: return _is_free(from, way, depth))
		var next := from + part
		# Pushed out of what they walk into; a corner takes more than one push.
		for push in 4:
			var contact := obstacles.hit(next, RADIUS_M, at.y, true, on_steps)
			if contact.is_empty():
				break
			# Traffic passes someone who only stands there; it does not carry them off.
			if contact.shape.is_car and contact.shape.velocity.length() > 0.5 and velocity.dot(contact.normal) > -0.3:
				break
			next += contact.normal * (contact.depth + 0.001)
			if push == 3:
				next = from
		at.x = next.x
		at.z = next.y


# Whether a walker at `from` in water `depth` deep can take the step `way`.
func _is_free(from: Vector2, way: Vector2, depth: float) -> bool:
	if DriveGround.leaves_map(simulation_node, from + way, way):
		return false
	var ahead := from + way.normalized() * AHEAD_M
	var y: float = simulation_node.get_walked_surface(ahead, at.y + DriveGround.STEP_UP_M).x
	if not is_finite(y):
		# In the rock already, as a tunnel's lining may stand a little inside: any way out will do.
		return is_nan(simulation_node.get_surface_below(from, at.y + DriveGround.STEP_UP_M))
	return y - at.y <= WALL_M or depth > WADE_M


func _climb(way: Vector2) -> float:
	if way == Vector2.ZERO:
		return 0.0
	var ahead := _flat(at) + way.normalized() * 0.6
	return maxf(_ground(ahead, at.y) - at.y, 0.0) / 0.6


# The feet on the ground, or down through the air to it, or afloat.
func _settle(delta: float) -> void:
	var here := _flat(at)
	var floor_y := _floor(here, at.y)
	if floor_y < at.y - FALL_M or (_fall > 0.0 and floor_y < at.y):
		_fall += GRAVITY * delta
		at.y = maxf(at.y - _fall * delta, floor_y)
		if at.y <= floor_y:
			_fall = 0.0
	else:
		_fall = 0.0
		at.y = lerpf(at.y, floor_y, 1.0 - exp(-SETTLE_RATE * delta))


# The legs: how far the poses reach follows the pace, and the cycle the ground really covered.
func _step(delta: float, moved: float) -> void:
	var pace := moved / delta if delta > 0.0 else 0.0
	lying = lerpf(lying, smoothstep(0.15, 0.8, pace), 1.0 - exp(-LIE_RATE * delta))
	if afloat > 0.5:
		reach = 0.0
		running = 0.0
		var rate := lerpf(STROKES.x, lerpf(STROKES.y, STROKES.z, smoothstep(SWIM_MPS, SWIM_HARD_MPS, pace)), lying)
		stroke += rate * delta
		if stroke >= 1.0:
			stroke = fposmod(stroke, 1.0)
			stroked.emit(_flat(at))
			_sound_step()
		return
	var wanted := 0.0
	if pace > 0.1 and _fall <= 0.0:
		wanted = lerpf(SLOW_REACH, 1.0, minf(pace / WALK_MPS, 1.0))
	reach = lerpf(reach, wanted, 1.0 - exp(-REACH_RATE * delta))
	running = lerpf(running, smoothstep(RUN_FROM_MPS, RUN_FULL_MPS, pace), 1.0 - exp(-REACH_RATE * delta))
	if wanted <= 0.0:
		return
	var was := phase
	phase += moved / stride_m()
	if floori(phase * 2.0) > floori(was * 2.0):
		_sound_step()
	phase = fposmod(phase, 1.0)


func _sound_step() -> void:
	var sound := get_node_or_null("/root/Sound")
	if sound != null:
		sound.play_at(WalkerSounds.step_event(simulation_node, at, obstacles.in_stand(_flat(at))), at, 0.0, STEP_HEARD_M)


## The ground a cycle of the legs covers now.
func stride_m() -> float:
	return _figure.stride_m(maxf(reach, SLOW_REACH), running)


func _draw(delta: float) -> void:
	# The figures face +Z.
	_figure.transform = Transform3D(Basis(Vector3.UP, heading + PI), at)
	arm = sin(PI * sqrt(_wave_s / WAVE_S))
	if afloat < 1.0:
		_figure.pose(delta, phase, reach, running if running > 0.001 else 0.0, arm)
	if afloat > 0.0:
		if afloat < 1.0:
			_figure.hold_pose()
		_figure.swim(stroke, lying)
		_figure.ease_from_held(smoothstep(0.0, 1.0, afloat))


# The ground or the steps before a door, or the roof they were put on: near the ground a building's
# floor is its yard's.
func _ground(point: Vector2, from_y: float) -> float:
	var walked := DriveGround.walked(simulation_node, point, from_y)
	var ground := walked.x
	var top := obstacles.roof_below(Vector3(point.x, from_y + DriveGround.STEP_UP_M, point.y))
	if from_y < ground + ON_ROOF_M and (walked.y > 0.0 or top > ground + LOW_DECK_M):
		return ground
	return maxf(ground, top)


# What holds them up there: the ground, or deep water.
func _floor(point: Vector2, from_y: float) -> float:
	var ground := _ground(point, from_y)
	var water: float = simulation_node.get_camera_water_surface_at(point)
	return maxf(ground, minf(water + lifted - FLOAT_M, from_y + DriveGround.STEP_UP_M)) if is_finite(water) else ground


# How much of them the water carries at this depth.
static func _deep(depth: float) -> float:
	return smoothstep(WADE_M, FLOAT_M - 0.05, depth)


func _water_depth(point: Vector2) -> float:
	var water: float = simulation_node.get_camera_water_surface_at(point)
	# A bridge's deck is over the water, whatever is under it.
	return maxf(water - _ground(point, at.y), 0.0) if is_finite(water) else 0.0


static func _flat(point: Vector3) -> Vector2:
	return Vector2(point.x, point.z)
