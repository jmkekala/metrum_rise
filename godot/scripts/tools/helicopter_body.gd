# SPDX-License-Identifier: GPL-3.0-or-later

## A helicopter outside the simulation (docs/vehicles.md "Flying"): where it is, how it tilts, its
## rotors, and what stops it. It reads no controls and holds no camera: `advance` is given how to
## fly, by the player (flying.gd) or by anything else that has a way to follow.
##
## An arcade model. The command names a speed; the difference tilts the machine, the tilt pulls it,
## and it settles there. Left alone it stops, levels out and holds its height. Near the ground the
## air under the rotor softens the descent, so holding down lands gently.
extends Node3D

const DriveGround := preload("res://scripts/tools/drive_ground.gd")
const DriveObstacles := preload("res://scripts/tools/drive_obstacles.gd")
const RotorDust := preload("res://scripts/tools/rotor_dust.gd")
const HelicopterModel := preload("res://scripts/tools/helicopter_model.gd")

const AHEAD_MPS := 58.0
const BACK_MPS := 18.0
const SIDE_MPS := 20.0
const CLIMB_MPS := 12.0
const SINK_MPS := 19.0
# How eagerly it goes for the speed asked for, 1/s, and the most it pulls, m/s², left alone or flown
# gently and with a stick pushed past HARD_FROM towards its end.
const EAGERNESS := 0.85
const SOFT_PULL := 9.5
const HARD_PULL := 14.5
const HARD_FROM := 0.6
# Flown hard, the nose trades height for speed: the share of the speed along it that dives or rises,
# at most so much, m/s, and the height over which a dive eases in.
const DIVE := 0.2
const SWOOP := 0.35
const MOST_DIVE_MPS := 5.0
const MOST_SWOOP_MPS := 14.0
const DIVE_OVER_M := Vector2(8.0, 25.0)
const CLIMB_RATE := 2.6
# The tilt a pull of 1 m/s² takes and what flying fast adds, radians, and the swing it moves with.
const PULL_TILT := 0.037
const CRUISE_TILT := 0.1
const TILT_SWING := 4.8
const TILT_DAMPING := 0.85
# Turning, rad/s, at a hover and at full speed, and how fast the turn follows, 1/s.
const TURN_RATE := 1.9
const FAST_TURN_RATE := 0.9
const TURN_FOLLOW := 3.6
# The share of its speed that a turn carries round with the nose, and the bank it takes.
const CARRY := 0.92
const BANK := 0.75
const MOST_BANK := 0.8
# It breathes a little at a hover.
const SWAY := 0.011
# The rotor's share of its full speed on the ground, and how fast it runs up and down, 1/s.
const IDLE := 0.72
const LIFT_OFF := 0.88
const RUN_UP := 0.55
const RUN_DOWN := 0.16
const ROTOR_RAD_S := 41.0
const TAIL_RAD_S := 210.0
# It flies this high over what is below at most, eased in over the band below.
const CEILING_M := 320.0
const CEILING_BAND_M := 45.0
# It touches down this fast at most, and brakes this hard, m/s², to come to it.
const TOUCH_MPS := 0.7
const FLARE := 6.5
# Skids on ground steeper than this do not hold.
const STEEPEST := 0.28
# Nor a ridge or a step that stands this much out of the plane between them.
const MOST_RIDGE_M := 0.25
# It keeps this much air over water and treetops.
const OVER_WATER_M := 1.2
const INTO_CROWNS_M := 1.0
# Ground that rises this much in one move is a wall, not a slope.
const CLIFF_M := 3.0
# The skids' half width and half length, the body's reach and the rotor's, with the rotor's height.
const SKID := Vector2(1.05, 1.5)
const BODY_REACH_M := 1.5
const ROTOR_REACH_M := HelicopterModel.ROTOR_M + 0.3
const ROTOR_UP_M := 3.2
const TREE_REACH_M := 3.6
const BOUNCE := 0.3
const RAYS := 8
# Lamps, cars, hedges and fences reach no higher than this.
const LOW_M := 4.0
# Over the tallest trees, so only the ground straight below is asked for.
const HIGH_M := 45.0
# Standing, it looks at what is under it this often: the city may be built on.
const STANDING_FEEL_S := 0.5
const MOVE_M := 1.5
const GRAVITY := 9.81
# No plant or water feels the rotor from higher than this, and no sand flies from the second. The
# clock of rotor_wind.gdshaderinc wraps after a hundred turns.
const WIND_M := 34.0
const DUST_M := 11.0
const ROTOR_WIND_PERIOD := 100.0 * TAU
const EDGE_BAND_M := 60.0


## How to fly, each from -1 to 1: ahead, nose to the left, sideways to the right, up.
class Command:
	var ahead := 0.0
	var turn := 0.0
	var aside := 0.0
	var climb := 0.0


## Something solid met, at so many m/s, and the skids on the ground.
signal bumped(into: float)
## The rotor went into a tree at so many m/s.
signal tree_cut(into: float)
## It knocked a road sign or marker post over, flying at this pace, m/s.
signal sign_felled(mps: float)
signal landed(at_mps: float)

var simulation_node: Node
var obstacles: DriveObstacles

var at := Vector3.ZERO
## 0 is -Z and left turns positive; the velocity in the world, m/s.
var heading := 0.0
var velocity := Vector3.ZERO
var yaw_rate := 0.0
## Nose down and right side down are negative and positive, radians.
var pitch := 0.0
var bank := 0.0
var on_ground := true
## The rotor's share of its full speed, and how hard it pulls, 0 to 1.
var rotor := 0.0
var load := 0.0
## How hard its wind blows on what is below, 0 to 1; 0 from WIND_M up.
var blows := 0.0
## Whether the engine runs; off, the rotor runs down.
var running := true
## The height over what is below.
var height := 0.0
## Its number among HelicopterModel.PAINTS.
var paint := 0

var _tilt_speed := Vector2.ZERO
var _roof := INF
var _floor := 0.0
var _can_land := true
var _why_not := ""
var _slope := Vector2.ZERO
var _felt_s := 0.0
var _time := 0.0
var _spin := 0.0
var _tail_spin := 0.0
var _wind_clock := 0.0
var _lamp_clock := 0.0
var _model: HelicopterModel
var _dust: RotorDust


func _init(simulation: Node, solid: DriveObstacles) -> void:
	simulation_node = simulation
	obstacles = solid
	_model = HelicopterModel.new()
	add_child(_model)
	_dust = RotorDust.new(simulation)
	add_child(_dust)
	visibility_changed.connect(_still_air)


## Stands it at `where`, nose to `yaw`, its rotor still or turning.
func stand(where: Vector3, yaw: float, turning := false) -> void:
	at = where
	heading = yaw
	velocity = Vector3.ZERO
	yaw_rate = 0.0
	_tilt_speed = Vector2.ZERO
	_feel()
	at.y = _floor
	on_ground = true
	running = true
	rotor = IDLE if turning else 0.0
	load = 0.0
	height = 0.0
	pitch = _slope.x
	bank = _slope.y
	_draw(0.0)


## The paint of HelicopterModel.PAINTS to fly in.
func wear(which: int) -> void:
	paint = which
	_model.wear(which)


## Draws it with fewer triangles from afar, as one that nobody flies.
func draw_far_levels() -> void:
	_model.full = false


func seat_pilot(seated: bool) -> void:
	_model.seat_pilot(seated)


## The pilot's door opens by a share of 1.
func open_crew(share: float) -> void:
	_model.open_crew(share)


## Its rear doors open by a share of 1; `is_empty` once the medics have its stretcher.
func open_rear(share: float, is_empty: bool) -> void:
	_model.open_rear(share, is_empty)


## Whether it can be put at `where` with room round it.
func has_room(where: Vector3) -> bool:
	var was := [at, _floor, _roof, _slope, _can_land, _why_not]
	at = where
	_feel()
	var ground := _floor
	var fits := _can_land and absf(ground - where.y) < 1.5
	at.y = ground + 0.1
	fits = fits and _contacts(at).is_empty()
	at = was[0]
	_floor = was[1]
	_roof = was[2]
	_slope = was[3]
	_can_land = was[4]
	_why_not = was[5]
	return fits


## Up from where it stands until nothing touches it, already flying; as it is where there is room.
func find_room() -> void:
	if not _contacts(at).is_empty() or not _can_land:
		rotor = 1.0
		on_ground = false
		for i in 40:
			at.y += 1.0
			_feel()
			if _contacts(at).is_empty() and at.y > _floor + 2.0:
				break
	_draw(0.0)


## Why it stays in the air here though it is as low as it goes, one plain line; empty where it lands.
func no_landing() -> String:
	return "" if on_ground or _can_land or at.y > _floor + 0.5 else _why_not


## Whether it stands on a building.
func on_roof() -> bool:
	return on_ground and at.y > DriveGround.height(simulation_node, Vector2(at.x, at.z), at.y) + 1.0


## One step of a machine nobody flies: only its rotor.
func idle(delta: float) -> void:
	_run_rotor(delta, Command.new())
	_draw(delta)


## One step. O(the shapes and building parts in the squares under it).
func advance(delta: float, command: Command) -> void:
	_time += delta
	_run_rotor(delta, command)
	obstacles.follow(Vector2(at.x, at.z), Vector2(velocity.x, velocity.z), at.y - _floor < DriveObstacles.TREETOPS_M)
	_felt_s += delta
	if not on_ground or command.climb > 0.05 or _felt_s > STANDING_FEEL_S:
		_felt_s = 0.0
		_feel()
	if on_ground and command.climb > 0.05 and rotor >= LIFT_OFF:
		on_ground = false
		velocity.y = 0.6
	if on_ground:
		velocity = Vector3.ZERO
		yaw_rate = 0.0
		at.y = _floor
		_swing(delta, _slope)
	else:
		_fly(delta, command)
	height = maxf(at.y - _floor, 0.0)
	_draw(delta)


func _run_rotor(delta: float, command: Command) -> void:
	var wanted := 0.0
	if running:
		wanted = 1.0 if not on_ground or command.climb > 0.05 else IDLE
	rotor = move_toward(rotor, wanted, (RUN_UP if wanted > rotor else RUN_DOWN) * delta)
	var pull := 0.0
	if not on_ground:
		pull = clampf(0.5 + 0.35 * command.climb + Vector2(pitch, bank).length(), 0.15, 1.0)
	load = lerpf(load, pull, 1.0 - exp(-4.0 * delta))


func _fly(delta: float, command: Command) -> void:
	var flat := Vector2(velocity.x, velocity.z)
	var nose := Vector2(-sin(heading), -cos(heading))
	var right := Vector2(-nose.y, nose.x)
	var fast := clampf(flat.dot(nose) / AHEAD_MPS, 0.0, 1.0)
	# The turn carries most of the speed round with the nose; the rest slides out of the bend.
	yaw_rate = lerpf(yaw_rate, command.turn * lerpf(TURN_RATE, FAST_TURN_RATE, fast), 1.0 - exp(-TURN_FOLLOW * delta))
	heading = wrapf(heading + yaw_rate * delta, -PI, PI)
	flat = flat.rotated(-yaw_rate * delta * CARRY)
	nose = nose.rotated(-yaw_rate * delta)
	right = right.rotated(-yaw_rate * delta)
	var ahead := command.ahead * (AHEAD_MPS if command.ahead > 0.0 else BACK_MPS)
	var wanted := nose * ahead + right * command.aside * SIDE_MPS
	wanted = _inside_map(wanted)
	var hard := smoothstep(HARD_FROM, 1.0, maxf(absf(command.ahead), absf(command.aside)))
	var pull := ((wanted - flat) * EAGERNESS).limit_length(lerpf(SOFT_PULL, HARD_PULL, hard))
	# Nose down pulls ahead, right side down pulls right.
	var lean := Vector2(-pull.dot(nose), pull.dot(right)) * PULL_TILT
	var turning := clampf(atan(flat.dot(nose) * -yaw_rate / GRAVITY) * BANK, -MOST_BANK, MOST_BANK)
	var still := 1.0 - minf(flat.length() / 6.0, 1.0)
	var sway := Vector2(sin(_time * 1.3) + 0.6 * sin(_time * 2.9), sin(_time * 1.7 + 1.0) + 0.6 * sin(_time * 2.3)) * SWAY * still
	_swing(delta, lean + Vector2(-CRUISE_TILT * fast, turning) + sway)
	var tilt := Vector2(pitch + CRUISE_TILT * fast, bank - turning) - sway
	flat += (nose * -tilt.x + right * tilt.y) / PULL_TILT * delta
	velocity.x = flat.x
	velocity.z = flat.y
	var climb := command.climb * (CLIMB_MPS if command.climb > 0.0 else SINK_MPS)
	var along := maxf(flat.dot(nose), 0.0) * sin(tilt.x) * hard
	if along < 0.0:
		climb -= minf(-along * DIVE, MOST_DIVE_MPS) * smoothstep(DIVE_OVER_M.x, DIVE_OVER_M.y, at.y - _floor)
	else:
		climb += minf(along * SWOOP, MOST_SWOOP_MPS)
	climb = minf(climb, (_floor + CEILING_M - at.y) / CEILING_BAND_M * CLIMB_MPS)
	# The cushion, and the ground rising ahead lifts it in good time.
	var sink := _soft_sink()
	climb = maxf(climb, -sink)
	var ahead_floor := _ahead_floor()
	if ahead_floor > _floor + 0.3:
		climb = maxf(climb, (ahead_floor + 1.0 - at.y) * 1.2)
	velocity.y = lerpf(velocity.y, climb, 1.0 - exp(-CLIMB_RATE * delta))
	velocity.y = maxf(velocity.y, -sink)
	var moves := maxi(ceili(velocity.length() * delta / MOVE_M), 1)
	for i in moves:
		_move(velocity * delta / moves)
	if at.y <= _floor + 0.01:
		at.y = _floor
		if command.climb <= 0.0 and _can_land and velocity.y <= 0.0 and Vector2(velocity.x, velocity.z).length() < 6.0:
			landed.emit(-velocity.y)
			on_ground = true
			velocity = Vector3.ZERO
		velocity.y = maxf(velocity.y, 0.0)


# The fastest sink from here that still settles softly. The last metre and a half goes gentler yet.
func _soft_sink() -> float:
	var over := maxf(at.y - _floor, 0.0)
	return sqrt(TOUCH_MPS * TOUCH_MPS + 2.0 * FLARE * over * minf(over / 1.5, 1.0))


# The speed fades out towards the map's edge.
func _inside_map(wanted: Vector2) -> Vector2:
	var half: Vector2 = simulation_node.get_terrain_world_size() * 0.5 - Vector2.ONE * DriveGround.EDGE_M
	for axis in 2:
		var here := at.x if axis == 0 else at.z
		var room := half[axis] - here * signf(wanted[axis])
		wanted[axis] *= clampf(room / EDGE_BAND_M, 0.0, 1.0)
	return wanted


func _move(step: Vector3) -> void:
	var next := at + step
	var flat := Vector2(next.x, next.z)
	var top: float = simulation_node.get_world_surface_height(flat)
	if top > at.y + CLIFF_M and _under_deck(flat) == INF:
		# A cliff's face: back off it, and up along it.
		_bounce(-Vector2(step.x, step.z).normalized())
		next = Vector3(at.x, next.y, at.z)
	var half: Vector2 = simulation_node.get_terrain_world_size() * 0.5 - Vector2.ONE * DriveGround.EDGE_M
	next.x = clampf(next.x, -half.x, half.x)
	next.z = clampf(next.z, -half.y, half.y)
	next.y = minf(next.y, _roof - ROTOR_UP_M - 0.4)
	at = next
	_feel()
	at.y = maxf(at.y, _floor)
	_fell_signs()
	for push in 3:
		var contacts := _contacts(at)
		if contacts.is_empty():
			break
		for contact: Vector4 in contacts:
			var away := Vector2(contact.x, contact.y)
			at.x += away.x * contact.z
			at.z += away.y * contact.z
			_bounce(away, contact.w > 0.0)


# Road signs and marker posts fall before it and don't move it.
func _fell_signs() -> void:
	var flat := Vector2(at.x, at.z)
	var way := Vector2(velocity.x, velocity.z)
	for shape in obstacles.signs_under(flat, BODY_REACH_M, at.y):
		obstacles.knock_over(shape, way if way.length() > 0.5 else shape.centre - flat)
		sign_felled.emit(velocity.length())


func _bounce(away: Vector2, tree := false) -> void:
	var into := -Vector2(velocity.x, velocity.z).dot(away)
	if into <= 0.0:
		return
	var change := away * into * (1.0 + BOUNCE)
	velocity.x += change.x
	velocity.z += change.y
	# The knock rocks it.
	var nose := Vector2(-sin(heading), -cos(heading))
	var knock := minf(into, 12.0) * 0.12
	_tilt_speed += Vector2(-away.dot(nose), away.dot(Vector2(-nose.y, nose.x))) * knock
	if tree:
		tree_cut.emit(into)
	else:
		bumped.emit(into)


# What it touches at `where`: xy is the way out, z the depth, w is 1 for a tree.
func _contacts(where: Vector3) -> Array[Vector4]:
	var found: Array[Vector4] = []
	var flat := Vector2(where.x, where.z)
	# The rotor's disc, and the body under it, against the buildings' walls.
	for ring: Array in [[ROTOR_UP_M, ROTOR_REACH_M], [0.7, BODY_REACH_M]]:
		var hub: Vector3 = where + Vector3.UP * float(ring[0])
		var reach: float = ring[1]
		var deepest := 0.0
		var out := Vector2.ZERO
		for ray in RAYS:
			var way := Vector2.from_angle(TAU * ray / RAYS)
			var share := obstacles.clear_share(hub, hub + Vector3(way.x, 0.0, way.y) * reach)
			if (1.0 - share) * reach > deepest:
				deepest = (1.0 - share) * reach
				out = -way
		if deepest > 0.02:
			found.append(Vector4(out.x, out.y, deepest, 0.0))
	# Trunks and crowns it is down among.
	for tree: DriveObstacles.Shape in obstacles.trees_round(flat, TREE_REACH_M):
		var away := flat - tree.centre
		var gap := away.length()
		if where.y < tree.base_y + tree.tall - INTO_CROWNS_M - 0.4 and gap < TREE_REACH_M and gap > 0.01:
			found.append(Vector4(away.x / gap, away.y / gap, minf(TREE_REACH_M - gap, 0.4), 1.0))
	if where.y - _floor < LOW_M:
		var contact := obstacles.hit(flat, BODY_REACH_M, where.y, false)
		if not contact.is_empty() and contact.shape.tall <= 0.0:
			found.append(Vector4(contact.normal.x, contact.normal.y, contact.depth, 0.0))
	return found


# The floor under the skids and the roof over the rotor: ground, roads, roofs, water and treetops.
func _feel() -> void:
	var nose := Vector2(-sin(heading), -cos(heading))
	var right := Vector2(-nose.y, nose.x)
	var here := Vector2(at.x, at.z)
	_roof = _under_deck(here)
	if at.y - _floor > HIGH_M:
		# No tree, water or slope matters up here: one look down, and all of it again lower down.
		_slope = Vector2.ZERO
		_can_land = false
		_why_not = ""
		_floor = _solid_y(here)
		if at.y - _floor > HIGH_M:
			return
	var ends := PackedFloat32Array()
	for corner: Vector2 in [Vector2(-1, 1), Vector2(1, 1), Vector2(-1, -1), Vector2(1, -1)]:
		ends.append(_solid_y(here + right * corner.x * SKID.x + nose * corner.y * SKID.y))
	var ahead := (ends[0] + ends[1] - ends[2] - ends[3]) / (4.0 * SKID.y)
	var aside := (ends[1] + ends[3] - ends[0] - ends[2]) / (4.0 * SKID.x)
	_slope = Vector2(atan(ahead), -atan(aside))
	var middle := (ends[0] + ends[1] + ends[2] + ends[3]) * 0.25
	var ridge := _solid_y(here) - middle
	var twist := absf(ends[0] + ends[3] - ends[1] - ends[2]) * 0.25
	_floor = maxf(middle, middle + ridge - 0.1)
	_can_land = _slope.length() < STEEPEST and maxf(ridge, twist) < MOST_RIDGE_M
	_why_not = "" if _can_land else "Too steep to land" if _slope.length() >= STEEPEST else "Too uneven to land"
	if not _can_land:
		_slope = Vector2.ZERO
		_floor = maxf(maxf(maxf(ends[0], ends[1]), maxf(ends[2], ends[3])), middle + ridge) + 0.3
	var water: float = simulation_node.get_camera_water_surface_at(here)
	if is_finite(water) and water + OVER_WATER_M > _floor and _floor < water + 0.1:
		_floor = water + OVER_WATER_M
		_can_land = false
		_why_not = "Can't land on water"
	for tree: DriveObstacles.Shape in obstacles.trees_round(here, TREE_REACH_M):
		var top: float = tree.base_y + tree.tall - INTO_CROWNS_M
		if top > _floor and at.y > top - 0.4:
			_floor = top
			_can_land = false
			_why_not = "Can't land on trees"


# The ground or roof at `point`, the nearest below the machine.
func _solid_y(point: Vector2) -> float:
	# With the bare rock that stands on the ground, which the surface's own height leaves out.
	var top: float = simulation_node.get_surface_below(point, at.y + DriveGround.STEP_UP_M)
	if not is_finite(top):
		top = simulation_node.get_world_surface_height(point)
	return maxf(top, obstacles.roof_below(Vector3(point.x, at.y + DriveGround.STEP_UP_M, point.y)))


# The underside of a deck over `point`; infinite with the sky above, or a hillside.
func _under_deck(point: Vector2) -> float:
	var top: float = simulation_node.get_world_surface_height(point)
	if top > at.y + DriveGround.STEP_UP_M and is_finite(simulation_node.get_surface_below(point, at.y + DriveGround.STEP_UP_M)):
		return top - 1.0
	return INF


# The ground it reaches in a moment at this speed.
func _ahead_floor() -> float:
	var highest := -INF
	for soon: float in [0.4, 0.9]:
		var point := Vector2(at.x + velocity.x * soon, at.z + velocity.z * soon)
		if _under_deck(point) == INF:
			highest = maxf(highest, simulation_node.get_world_surface_height(point))
	return highest


# The tilt swings towards `wanted` and settles.
func _swing(delta: float, wanted: Vector2) -> void:
	var swing := TILT_SWING * (2.0 if on_ground else 1.0)
	var steps := maxi(ceili(delta * 120.0), 1)
	for i in steps:
		var step := delta / steps
		_tilt_speed += ((wanted - Vector2(pitch, bank)) * swing * swing - _tilt_speed * 2.0 * TILT_DAMPING * swing) * step
		pitch += _tilt_speed.x * step
		bank += _tilt_speed.y * step


func _draw(delta: float) -> void:
	_spin = fposmod(_spin + ROTOR_RAD_S * rotor * delta, TAU)
	_tail_spin = fposmod(_tail_spin + TAIL_RAD_S * rotor * delta, TAU)
	var frame := Basis(Vector3.UP, heading) * Basis(Vector3.RIGHT, pitch) * Basis(Vector3.BACK, -bank)
	global_transform = Transform3D(frame, at)
	_model.show_rotors(rotor, _spin, _tail_spin)
	_lamp_clock = fposmod(_lamp_clock + delta, HelicopterModel.PERIOD_S)
	_model.show_lamps(running and rotor > 0.1, _lamp_clock)
	_blow(delta)


# The wind under the rotor (rotor_wind.gdshaderinc): little of it at flat pitch on the ground.
func _blow(delta: float) -> void:
	if not is_inside_tree() or not is_visible_in_tree():
		return
	_wind_clock = fposmod(_wind_clock + delta, ROTOR_WIND_PERIOD)
	var over := over_floor()
	blows = clampf((rotor - 0.2) / 0.8, 0.0, 1.0)
	blows *= blows * lerpf(0.25, 1.0, minf(load * 2.0, 1.0))
	if over > WIND_M:
		blows = 0.0
	var hub := global_transform * Vector3(0.0, ROTOR_UP_M, 0.0)
	RenderingServer.global_shader_parameter_set("rotor_wind", Vector4(hub.x, hub.y, hub.z, blows))
	RenderingServer.global_shader_parameter_set("rotor_wind_clock", _wind_clock)
	_dust.follow(at, blows > 0.05 and over < DUST_M, delta)


## The metres from the skids to what is under them.
func over_floor() -> float:
	return maxf(at.y - _floor, 0.0)


func _exit_tree() -> void:
	RenderingServer.global_shader_parameter_set("rotor_wind", Vector4.ZERO)


func _still_air() -> void:
	if not is_inside_tree() or not is_visible_in_tree():
		RenderingServer.global_shader_parameter_set("rotor_wind", Vector4.ZERO)
