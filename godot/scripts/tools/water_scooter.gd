# SPDX-License-Identifier: GPL-3.0-or-later

## The water scooter (docs/vehicles.md "Water scooter"): a jet of water drives and steers it, so it
## turns under power and runs on straight without. It lifts out of the water as it gains speed, slides
## wide through a bend, leaves the crests at full speed and runs aground gently. Its rider falls in
## after a crash and climbs back on, unharmed. drive_mode.gd steers it, the way it does scooter.gd.
extends Node3D

const DriveGround := preload("res://scripts/tools/drive_ground.gd")
const DriveObstacles := preload("res://scripts/tools/drive_obstacles.gd")
const WalkerFigure := preload("res://scripts/tools/walker_figure.gd")
const WaterSurface := preload("res://scripts/tools/water_surface.gd")
const WaterWake := preload("res://scripts/tools/water_wake.gd")
const WaterSpray := preload("res://scripts/tools/water_spray.gd")
const WaterMirrored := preload("res://scripts/tools/water_mirrored.gd")

const MODEL := "res://assets/models/water_scooter/viri.glb"
const WindowMaterials := preload("res://scripts/renderers/window_materials.gd")
const SURFACE := preload("res://scripts/shaders/water_scooter.gdshader")
## Its width and length, metres.
const SIZE_M := Vector2(1.2, 3.2)

## The most it does, m/s.
const TOP_MPS := 25.0
const THRUST := 7.0
const DRAG := THRUST / (TOP_MPS * TOP_MPS)
# Off the throttle the hull settles and the water holds it, per second.
const HOLD := 0.32
const BRAKING := 5.5
const BACK_MPS := 2.4
# How fast the jet builds up and dies, per second.
const SPOOL := Vector2(3.2, 4.5)
# Yaw rates under full jet: at a stand, at its best and at top speed; and the share left without a jet.
const YAW_STILL := 1.0
const YAW_BEST := 1.55
const YAW_TOP := 0.8
const BEST_MPS := 9.0
const YAW_COASTING := 0.16
const YAW_RATE := 4.0
# How the keel turns a slide into way: per second, at most this much, and the share that is kept.
const KEEL := 2.6
const KEEL_MOST := 11.0
const KEPT := 0.55
# With the handbrake the stern is let go.
const LOOSE := 0.3
const LOOSE_YAW := 1.5
# It planes between these speeds, and stands this much higher then.
const PLANING_MPS := Vector2(4.0, 11.0)
const RISE_M := 0.13
# Its own and the rider's weight press the model this far under its drawn waterline, and less as it planes.
const SITS_M := Vector2(0.10, 0.03)
# The nose is up most as it climbs onto its own bow wave.
const NOSE_HUMP := 0.13
const NOSE_PLANING := 0.045
const LEAN_MOST := 0.55
# The water's push: a spring under the hull, never pulling it down harder than its weight.
const FLOAT_SPRING := 70.0
const FLOAT_DAMPING := 9.0
const GRAVITY := 9.81
const TURN_SPRING := 45.0
const TURN_DAMPING := 9.0
# At full speed the water is this much harder under the hull, and gives this much less way.
const HARDER := Vector2(2.1, 1.5)
# Coming down out of the air the hull is stopped this much harder for a moment, and loses this share of its way
# for each m/s, at most the second.
const SLAM := 2.6
const SLAM_S := 0.16
const SLAM_COSTS := Vector2(0.018, 0.09)
# The hull bites quicker into a bend at speed.
const BITES := 1.45
const CLEAR_M := 0.14
# How far the short chop shakes the hull at full speed, metres a metre of it, and how far it nods.
const CHOP_LIFT := 0.55
const CHOP_NOD := 0.35
const SPLASH_MPS := 0.9
# Water it needs, and where it sits on the bottom.
const DRAFT_M := 0.42
const AGROUND_M := 0.22
const AGROUND_HOLD := 5.0
# Its hull begins to rub on the bottom in this much water.
const RUBS_M := 0.36
const KEEL_M := 0.22
const HALF_M := 1.35
const RADIUS_M := 0.55
const MOVE_M := 0.3
# Harder than this and the rider flies off.
const THROWN_MPS := 6.0
# Falling in: how far they are thrown, how long that and coming up again takes, and how long climbing back on does.
const FLUNG_M := Vector2(1.6, 4.5)
const FLUNG_S := 0.8
# How high they fly over the bars on the way, and the hull's half width and half length with the room a body
# lying in the water needs beside it.
const FLUNG_UP_M := 1.15
const HULL_M := Vector2(0.6, 1.6)
const BODY_M := 1.15
# Which ways are tried for water to fall into, as turns from the way they were going.
const FLUNG_TURNS: Array[float] = [0.0, 0.6, -0.6, 1.1, -1.1, 1.6, -1.6, 2.2, -2.2, PI]
const FLUNG_DEEP_M := 0.8
const UNDER_S := 0.9
const CLIMB_S := 0.9
# How high over the saddle they cross.
const CLIMB_OVER_M := 0.45
# The safety cord: where it is clipped by the bars, its coils, and further than this it has come off.
const CORD_AT := Vector3(0.10, 0.0, -0.05)
const CORD_TURNS := 11
const CORD_WIDE_M := 0.011
const CORD_THICK_M := 0.0028
const CORD_MOST_M := 0.6
const BOARD_M := 1.5

## It came down on the water at this many m/s.
signal landed(mps: float)
## Something solid was hit at this many m/s.
signal struck(mps: float)
## Its hull runs onto the bottom at `mps`.
signal grounded(mps: float)
## The rider went into the water.
signal fell_in(at: Vector3)

var simulation_node: Node
var obstacles: DriveObstacles
var water: WaterSurface
## The waves it leaves and the water it throws up.
var wake: WaterWake
var spray := WaterSpray.new()

## The still water's level under it is `at.y` less how it rides.
var at := Vector3.ZERO
var heading := 0.0
## Forward speed, m/s.
var speed := 0.0
## The angle between its way and its nose, left positive.
var slide := 0.0
## The jet, 0 to 1.
var jet := 0.0
var is_ridden := false
## 1 on the plane, 0 lying in the water.
var planing := 0.0
## How hard its hull rubs on the bottom, 0 to 1.
var rubs := 0.0

var _velocity := Vector2.ZERO
var _yaw := 0.0
var _rise := 0.0
var _airborne := false
var _level := 0.0
var _pitch := 0.0
var _roll := 0.0
var _pitch_speed := 0.0
var _roll_speed := 0.0
var _turn := 0.0
var _bucket_down := 0.0
var _up := 0.0
var _wet := 1.0
# Falling in: seconds since, or below zero on board.
var _slam_s := 0.0
# What the short waves do to the hull now: up, and the nose.
var _chop := Vector2.ZERO
var _fallen_s := -1.0
# The way they face as they fall, and how far they turn in the water to face the scooter.
var _falls_facing := 0.0
var _turns_back := 0.0
var _climb_s := -1.0
var _climb_from := Transform3D.IDENTITY
var _flung := Vector2.ZERO
var _held := 0
var _delta := 0.0
var _root := Node3D.new()
var _surface := ShaderMaterial.new()
var _cord: MeshInstance3D
## Draws it in the lake's mirror; the player's figures are added to it.
var mirrored := WaterMirrored.new()
var _steer: Node3D
var _nozzle: Node3D
var _bucket: Node3D
var _steer_rest := Transform3D.IDENTITY
var _grips: Array[Vector3] = [Vector3(0.34, 0.876, 0.32), Vector3(-0.34, 0.876, 0.32)]


func _init(simulation: Node, solid: DriveObstacles) -> void:
	name = "WaterScooter"
	simulation_node = simulation
	obstacles = solid
	water = WaterSurface.new(simulation)
	wake = WaterWake.new(simulation)
	visible = false
	add_child(_root)
	add_child(mirrored)
	add_child(wake)
	add_child(spray)


## Whether it floats at `place`, all of it.
static func floats_at(simulation: Node, place: Vector2, yaw := 0.0) -> bool:
	var ahead := Vector2(-sin(yaw), -cos(yaw)) * HALF_M
	return _depth(simulation, place) > DRAFT_M and _depth(simulation, place + ahead) > DRAFT_M \
		and _depth(simulation, place - ahead) > DRAFT_M


## Lays it on the water at `where`, pointing to `yaw`, with someone on it.
func begin(where: Vector3, yaw: float) -> void:
	_build()
	at = where
	heading = yaw
	_level = _level_at(Vector2(at.x, at.z))
	at.y = _level
	_still()
	is_ridden = true
	visible = true
	water.advance(1.0, Vector2(at.x, at.z))
	_draw()


## Leaves it floating.
func park() -> void:
	is_ridden = false
	if _cord != null:
		_cord.visible = false
	wake.leave()
	_still()
	_draw()


## Whether its rider is in the water, or climbing out of it.
func is_down() -> bool:
	return _fallen_s >= 0.0 or _climb_s >= 0.0


## How fast it moves over the water, whichever way it points, m/s.
func travels_at() -> float:
	return _velocity.length()


## Whether the hull is clear of the water.
func is_airborne() -> bool:
	return _airborne


## How it goes over the water, m/s.
func velocity() -> Vector2:
	return _velocity


## Where the jet leaves it.
func stern() -> Vector3:
	return _root.transform * Vector3(0.0, 0.0, -1.55)


## Where the bow cuts the water, by how far it has lifted out of it.
func cut() -> Vector3:
	return _root.transform * Vector3(0.0, -0.05, lerpf(1.15, 0.1, planing))


## How far it leans into a bend, left positive.
func lean() -> float:
	return -_roll


## One step: `pedal` 1 opens the jet, -1 lowers the bucket over it to brake and then go back; `turn` 1 is
## full left; `leaning` moves the rider's weight; the handbrake lets the stern slide.
func advance(delta: float, pedal: float, turn: float, leaning := 0.0, handbrake := false, _boost := false,
		_hop := false) -> void:
	_delta = delta
	if delta <= 0.0:
		_draw()
		return
	var here := Vector2(at.x, at.z)
	water.advance(delta, here)
	obstacles.follow(here, _velocity)
	if is_down():
		if _climb_s >= 0.0:
			_climb_s += delta
			if _climb_s >= CLIMB_S:
				_climb_s = -1.0
		else:
			_fallen_s += delta
		pedal = 0.0
		turn = 0.0
		handbrake = false
	var wanted := maxf(pedal, 0.0)
	jet = lerpf(jet, wanted, 1.0 - exp(-(SPOOL.x if wanted > jet else SPOOL.y) * delta))
	_bucket_down = move_toward(_bucket_down, float(pedal < -0.05), 5.0 * delta)
	_wet = move_toward(_wet, 0.0 if _airborne else 1.0, 8.0 * delta)
	_turn = lerpf(_turn, turn, 1.0 - exp(-9.0 * delta))
	_push(delta, pedal, handbrake)
	_go(delta)
	_ride_water(delta, leaning)
	_touch_bottom()
	_draw()
	var tail := stern()
	wake.lay(Vector2(at.x, at.z), _ahead(), Vector2(tail.x, tail.z), _velocity.length(), maxf(jet, 0.4 * planing),
		not _airborne)
	if not _airborne:
		spray.run(delta, cut(), tail, _velocity, _level, lean(), jet)


## Puts `figure` on the saddle with the hands on the bars, or in the water beside it.
func seat(figure: WalkerFigure) -> void:
	figure.blow(absf(speed))
	if not is_down():
		_sit(figure)
		return
	if _climb_s >= 0.0:
		# Up beside the hull, across above the saddle, then down onto it.
		var climb := clampf(_climb_s / CLIMB_S, 0.0, 1.0)
		var across := smoothstep(0.2, 0.72, climb)
		_hold(figure, 2)
		_sit(figure)
		figure.ease_from_held(across)
		var seat_y := figure.global_position.y
		var over := _climb_from.interpolate_with(figure.global_transform, across)
		over.origin.y = lerpf(_climb_from.origin.y, seat_y + CLIMB_OVER_M, smoothstep(0.0, 0.4, climb)) \
			- CLIMB_OVER_M * smoothstep(0.68, 1.0, climb)
		figure.global_transform = over
		return
	var thrown := clampf(_fallen_s / FLUNG_S, 0.0, 1.0)
	var place := Vector2(at.x, at.z) + _flung * thrown
	# Under, and up again turned to the scooter.
	var under := smoothstep(FLUNG_S * 0.8, FLUNG_S + 0.2, _fallen_s) * (1.0 - smoothstep(FLUNG_S + 0.3, FLUNG_S + UNDER_S, _fallen_s))
	var facing := _falls_facing + _turns_back * smoothstep(FLUNG_S, FLUNG_S + UNDER_S, _fallen_s)
	var afloat := Transform3D(Basis(Vector3.UP, facing), Vector3(place.x, _level + water.swell(Vector2(place.x, place.y)) - WalkerFigure.AFLOAT_M - 0.45 * under, place.y))
	if _fallen_s < FLUNG_S:
		_hold(figure, 1)
		figure.tumble(_fallen_s)
		figure.ease_from_held(smoothstep(0.0, 0.25, _fallen_s))
		var over := _root.global_transform.interpolate_with(afloat, thrown)
		# Up and over first, and down once clear of the hull.
		over.origin.y = lerpf(_root.global_position.y, afloat.origin.y, thrown * thrown * thrown) + sin(thrown * PI) * FLUNG_UP_M
		figure.global_transform = over
		return
	if _held < 3:
		_held = 3
		figure.hold_pose()
	figure.swim(0.0, 0.0)
	figure.ease_from_held(smoothstep(FLUNG_S, FLUNG_S + 0.5, _fallen_s))
	figure.global_transform = afloat


## Whether the rider has come up again and swims on their own.
func has_swimmer() -> bool:
	return _fallen_s >= FLUNG_S + UNDER_S


## Where they swim then, and the way they face.
func swimmer() -> Vector3:
	var place := Vector2(at.x + _flung.x, at.z + _flung.y)
	return Vector3(place.x, _level + water.swell(place), place.y)


func swimmer_yaw() -> float:
	return atan2(_flung.x, _flung.y)


## Has `figure` climb aboard from where it swims.
func climb_aboard(figure: WalkerFigure) -> void:
	_climb_s = 0.0
	_climb_from = figure.global_transform
	_held = 0


## Throws the rider in, going on at `mps` along `way`.
func throw_off(mps: float, way: Vector2) -> void:
	if is_down():
		return
	_fallen_s = 0.0
	_held = 0
	if _cord != null:
		_cord.visible = false
	_flung = _way_clear(clampf(mps * 0.35, FLUNG_M.x, FLUNG_M.y), way.normalized())
	var astern := _flung.normalized().dot(_ahead()) < -0.8
	# Over the stern they fall backwards.
	_falls_facing = heading + PI if astern else atan2(_flung.x, _flung.y)
	_turns_back = 0.0 if astern else PI
	spray.burst(Vector3(at.x + _flung.x, _level, at.z + _flung.y), Vector2.ZERO, 0.8)
	wake.splash(Vector2(at.x, at.z) + _flung, 0.7)
	fell_in.emit(at + Vector3(_flung.x, 0.0, _flung.y))


# Where the rider lands from the middle of the scooter: `far` along `way`, or as near to that way as the water
# is deep and open, always clear of the hull; the deepest place when none is.
func _way_clear(far: float, way: Vector2) -> Vector2:
	var here := Vector2(at.x, at.z)
	var best := Vector2.ZERO
	var deepest := -INF
	for turn in FLUNG_TURNS:
		var going := way.rotated(turn)
		var flung := going * maxf(far if turn == 0.0 else 0.0, hull_reach(going, heading) + BODY_M)
		var depth := _depth(simulation_node, here + flung)
		if depth >= FLUNG_DEEP_M and obstacles.hit(here + flung, 0.4, _level).is_empty():
			return flung
		if depth > deepest:
			deepest = depth
			best = flung
	return best


## How far the hull reaches from its middle along `way` when it points along `yaw`.
static func hull_reach(way: Vector2, yaw: float) -> float:
	var ahead := Vector2(-sin(yaw), -cos(yaw))
	return minf(HULL_M.x / maxf(absf(way.dot(ahead.orthogonal())), 0.001), HULL_M.y / maxf(absf(way.dot(ahead)), 0.001))


## Somebody or something was run into at `mps`.
func run_into(mps: float, way: Vector2) -> void:
	if mps > THROWN_MPS:
		throw_off(mps, way)
	_velocity *= 0.4


func _hold(figure: WalkerFigure, part: int) -> void:
	if _held < part:
		_held = part
		figure.hold_pose()


func _sit(figure: WalkerFigure) -> void:
	figure.global_transform = _root.global_transform
	# Up off the saddle over the waves, the knees taking the blows.
	figure.sit_astride(_bars(), _grips, _up, _roll, clampf(absf(speed) / TOP_MPS, 0.0, 1.0))
	_tie(figure.wrist(false))


# The cord that stops the engine if they fall: from the left wrist to the switch by the bars.
func _tie(wrist: Vector3) -> void:
	if _steer == null:
		return
	var way := _steer.transform * CORD_AT - wrist
	_cord.visible = way.length() < CORD_MOST_M
	_cord.transform = Transform3D(Basis.looking_at(-way.normalized(), Vector3.UP) * Basis.from_scale(Vector3(1.0, 1.0, way.length())), wrist)


# A coil one metre long along Z, drawn out to its length by `_tie`.
static func _coil() -> ArrayMesh:
	var tool := SurfaceTool.new()
	tool.begin(Mesh.PRIMITIVE_TRIANGLES)
	var steps := CORD_TURNS * 9
	for i in steps + 1:
		var share := float(i) / steps
		var angle := share * CORD_TURNS * TAU
		# Straight at both ends.
		var wide := CORD_WIDE_M * smoothstep(0.0, 0.12, share) * smoothstep(1.0, 0.88, share)
		var out := Vector3(cos(angle), sin(angle), 0.0)
		for side in 5:
			var round_it := TAU * side / 5.0
			var normal := (out * cos(round_it) + Vector3.BACK * sin(round_it)).normalized()
			tool.set_normal(normal)
			# Along Z the mesh is drawn together to about a quarter, so the cord is thicker that way.
			tool.add_vertex(out * wide + Vector3(0, 0, share) + normal * CORD_THICK_M * Vector3(1.0, 1.0, 4.0))
	for i in steps:
		for side in 5:
			var a := i * 5 + side
			var b := i * 5 + (side + 1) % 5
			for index: int in [a, a + 5, b, b, a + 5, b + 5]:
				tool.add_index(index)
	return tool.commit()


func _bars() -> Transform3D:
	return _steer.transform if _steer != null else Transform3D.IDENTITY


func _still() -> void:
	speed = 0.0
	slide = 0.0
	jet = 0.0
	planing = 0.0
	_velocity = Vector2.ZERO
	_yaw = 0.0
	_rise = 0.0
	_airborne = false
	_pitch = 0.0
	_roll = 0.0
	_pitch_speed = 0.0
	_roll_speed = 0.0
	_turn = 0.0
	_bucket_down = 0.0
	_up = 0.0
	_wet = 1.0
	_slam_s = 0.0
	_chop = Vector2.ZERO
	_fallen_s = -1.0
	_climb_s = -1.0


func _ahead() -> Vector2:
	return Vector2(-sin(heading), -cos(heading))


# The jet, the brake, the drag and the keel, in the hull's frame.
func _push(delta: float, pedal: float, handbrake: bool) -> void:
	var ahead := _ahead()
	var side := Vector2(ahead.y, -ahead.x)
	var on := _velocity.dot(ahead)
	var off := _velocity.dot(side)
	var fast := clampf((absf(on) - BEST_MPS) / (TOP_MPS - BEST_MPS), 0.0, 1.0)
	var rate := lerpf(YAW_BEST, YAW_TOP, fast) if absf(on) > BEST_MPS \
		else lerpf(YAW_STILL, YAW_BEST, absf(on) / BEST_MPS)
	var power := maxf(jet, 0.55 * _bucket_down)
	var wanted := _turn * rate * lerpf(YAW_COASTING * minf(absf(on) / 6.0, 1.0), 1.0, power)
	if handbrake:
		wanted *= LOOSE_YAW
	# Going back it steers like a car would.
	if on < -0.3:
		wanted = -wanted
	_yaw = lerpf(_yaw, wanted, 1.0 - exp(-YAW_RATE * lerpf(1.0, BITES, fast) * delta * _wet))
	heading = wrapf(heading + _yaw * delta, -PI, PI)
	# Only a pump in the water pushes.
	# Nor one with its intake on the bottom.
	var depth := _depth(simulation_node, Vector2(at.x, at.z))
	var stuck := 1.0 - smoothstep(AGROUND_M, DRAFT_M, depth)
	on += (THRUST * jet * (1.0 - _bucket_down) * (1.0 - stuck) * _wet - DRAG * on * absf(on)) * delta
	on *= exp(-HOLD * (1.0 - jet) * _wet * delta)
	if pedal < -0.05 and not _airborne:
		on = move_toward(on, -BACK_MPS, (BRAKING if on > 0.0 else 1.6) * _bucket_down * absf(pedal) * delta)
	if stuck > 0.0:
		# The jet still pulls it off backwards.
		if on > 0.0 or pedal >= 0.0:
			on *= exp(-AGROUND_HOLD * stuck * delta)
		off *= exp(-AGROUND_HOLD * stuck * delta)
	var grip := (LOOSE if handbrake else 1.0) * _wet
	var held := clampf(off * KEEL * lerpf(1.0, BITES, fast), -KEEL_MOST, KEEL_MOST) * grip * delta
	off -= held
	on += absf(held) * KEPT * signf(on) * minf(absf(on) / 5.0, 1.0)
	_velocity = ahead * on + side * off
	# The hull turned under it.
	ahead = _ahead()
	speed = _velocity.dot(ahead)
	slide = clampf(ahead.angle_to(_velocity.normalized()), -1.4, 1.4) if speed > 0.8 else 0.0


func _go(delta: float) -> void:
	var left := _velocity * delta
	while left.length() > 0.0001:
		var step := left.limit_length(MOVE_M)
		left -= step
		var here := Vector2(at.x, at.z)
		if DriveGround.leaves_map(simulation_node, here + step, step) or not _can_go(here, step):
			var mps := _velocity.length()
			_velocity *= 0.0
			if mps > 1.5:
				struck.emit(mps)
			if mps > THROWN_MPS * 1.6:
				throw_off(mps, step)
			break
		at.x += step.x
		at.z += step.y
	_push_out()


# There is water for its keel, or more of it than here.
func _can_go(from: Vector2, step: Vector2) -> bool:
	var lead := step.normalized() * HALF_M * 0.8
	var next := _depth(simulation_node, from + step + lead)
	return next > AGROUND_M * 0.5 or next > _depth(simulation_node, from + lead)


func _push_out() -> void:
	for along: float in [HALF_M * 0.7, -HALF_M * 0.5]:
		var place := Vector2(at.x, at.z) + _ahead() * along
		var hit := obstacles.hit(place, RADIUS_M, at.y)
		if hit.is_empty():
			continue
		var normal: Vector2 = hit["normal"]
		var into := -_velocity.dot(normal)
		at.x += normal.x * float(hit["depth"])
		at.z += normal.y * float(hit["depth"])
		if into <= 0.0:
			continue
		_velocity += normal * into * 1.25
		if into > 1.0:
			struck.emit(into)
		if into > THROWN_MPS:
			throw_off(into, -normal)


# The hull on the waves: a height at the bow, the stern and both sides.
func _ride_water(delta: float, leaning: float) -> void:
	var here := Vector2(at.x, at.z)
	var ahead := _ahead()
	var side := Vector2(ahead.y, -ahead.x)
	_level = lerpf(_level, _level_at(here), 1.0 - exp(-6.0 * delta))
	planing = lerpf(planing, smoothstep(PLANING_MPS.x, PLANING_MPS.y, absf(speed)), 1.0 - exp(-2.5 * delta))
	var bow := water.wave(here + ahead * HALF_M)
	var tail := water.wave(here - ahead * HALF_M)
	var left := water.wave(here + side * 0.5)
	var right := water.wave(here - side * 0.5)
	var bed := _level - _depth(simulation_node, here)
	var floats := maxf(_level + (bow + tail + left + right) * 0.25 + RISE_M * planing, bed + 0.12)
	var pace := clampf(absf(speed) / TOP_MPS, 0.0, 1.0)
	_slam_s = maxf(_slam_s - delta, 0.0)
	var pressed := FLOAT_SPRING * lerpf(1.0, HARDER.x, pace) * (floats - at.y) \
		- FLOAT_DAMPING * lerpf(1.0, HARDER.y, pace) * (SLAM if _slam_s > 0.0 and _rise < 0.0 else 1.0) * _rise
	_rise += maxf(pressed, -GRAVITY) * delta
	at.y += _rise * delta
	var over := at.y - floats
	if not _airborne and over > CLEAR_M:
		_airborne = true
	elif _airborne and over < 0.03:
		_airborne = false
		if _rise < -SPLASH_MPS:
			_slam_s = SLAM_S
			_velocity *= 1.0 - minf(-_rise * SLAM_COSTS.x, SLAM_COSTS.y)
			landed.emit(-_rise)
			spray.burst(Vector3(at.x, _level, at.z), _velocity, clampf(-_rise / 4.0, 0.0, 1.0))
			wake.splash(here, clampf(-_rise / 4.0, 0.0, 1.0))
	var hump := exp(-pow((absf(speed) - 5.5) / 2.6, 2.0)) * jet
	var nose := NOSE_HUMP * hump + NOSE_PLANING * planing * (0.5 + 0.5 * jet) - 0.05 * leaning
	var pitch := atan2(bow - tail, 2.0 * HALF_M) * lerpf(1.0, 0.75, planing) + nose
	var roll := clampf(-_yaw * absf(speed) / GRAVITY * 0.85, -LEAN_MOST, LEAN_MOST) - _turn * 0.05
	roll += atan2(left - right, 1.0) * lerpf(0.9, 0.35, planing)
	if _airborne:
		pitch = _pitch - 0.25 * _rise / GRAVITY - 0.1
	var weak := 0.25 if _airborne else lerpf(1.0, HARDER.x, pace)
	var firm := 1.0 if _airborne else lerpf(1.0, HARDER.y, pace)
	_pitch_speed += ((pitch - _pitch) * TURN_SPRING * weak - _pitch_speed * TURN_DAMPING * firm) * delta
	_roll_speed += ((roll - _roll) * TURN_SPRING * weak - _roll_speed * TURN_DAMPING * firm) * delta
	_pitch = clampf(_pitch + _pitch_speed * delta, -0.5, 0.6)
	_roll = clampf(_roll + _roll_speed * delta, -0.7, 0.7)
	var chop := water.chop(here + ahead * HALF_M)
	var shaken := planing * pace * (0.0 if _airborne else 1.0)
	_chop = _chop.lerp(Vector2(chop * CHOP_LIFT, chop * CHOP_NOD) * shaken, 1.0 - exp(-30.0 * delta))
	_up = lerpf(_up, clampf(planing * 0.35 + absf(_rise) * 0.25 + (0.5 if _airborne else 0.0), 0.0, 1.0),
		1.0 - exp(-5.0 * delta))


# The bow, the middle or the stern on the bed, whichever lies shallowest.
func _touch_bottom() -> void:
	var here := Vector2(at.x, at.z)
	var ahead := _ahead() * HALF_M * 0.8
	var least := minf(_depth(simulation_node, here), minf(_depth(simulation_node, here + ahead), _depth(simulation_node, here - ahead)))
	var was := rubs
	rubs = 0.0 if _airborne else 1.0 - smoothstep(AGROUND_M, RUBS_M, least)
	if was < 0.1 and rubs >= 0.1 and _velocity.length() > 1.0:
		grounded.emit(_velocity.length())


## Under this nothing stands up through its hull, a height in the world.
func keel_y() -> float:
	return at.y - KEEL_M


func _level_at(place: Vector2) -> float:
	var level: float = simulation_node.get_camera_water_surface_at(place)
	return level if is_finite(level) else _level


static func _depth(simulation: Node, place: Vector2) -> float:
	var level: float = simulation.get_camera_water_surface_at(place)
	# The bed, not a bridge over it.
	return level - DriveGround.height(simulation, place, level) if is_finite(level) else 0.0


func _draw() -> void:
	# The model faces +Z.
	_root.transform = Transform3D(Basis(Vector3.UP, heading + PI) * Basis(Vector3.RIGHT, -_pitch - _chop.y)
		* Basis(Vector3.BACK, _roll), at + Vector3.UP * (_chop.x - lerpf(SITS_M.x, SITS_M.y, planing)))
	if _steer == null:
		return
	_steer.transform = _steer_rest * Transform3D(Basis(Vector3.UP, _turn * deg_to_rad(25.0)), Vector3.ZERO)
	_nozzle.basis = Basis(Vector3.UP, -_turn * deg_to_rad(20.0))
	_bucket.basis = Basis(Vector3.RIGHT, -_bucket_down * deg_to_rad(78.0))


func _build() -> void:
	if _steer != null:
		return
	var model: Node3D = (load(MODEL) as PackedScene).instantiate()
	_root.add_child(model)
	_surface.shader = SURFACE
	for part: MeshInstance3D in model.find_children("*", "MeshInstance3D", true, false):
		part.set_surface_override_material(0, _surface)
	mirrored.add(model)
	var red := StandardMaterial3D.new()
	red.albedo_color = Color(0.72, 0.09, 0.06)
	red.roughness = 0.45
	red.cull_mode = BaseMaterial3D.CULL_DISABLED
	_cord = MeshInstance3D.new()
	_cord.mesh = _coil()
	_cord.material_override = WindowMaterials.create(red)
	_cord.visible = false
	_root.add_child(_cord)
	_steer = model.find_child("steer", true, false)
	_steer_rest = _steer.transform
	_nozzle = model.find_child("nozzle", true, false)
	_bucket = model.find_child("bucket", true, false)
	for i in 2:
		_grips[i] = _steer_rest.affine_inverse() * _grips[i]
