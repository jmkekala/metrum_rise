# SPDX-License-Identifier: GPL-3.0-or-later

## The city's people round the player (docs/vehicles.md "People react"): they are solid, step or jump out of
## the way, and stumble or fall and get up again when run into. What the player leaves standing in their
## way stops them; most say what they think of it with an arm, and they walk round it. The simulation knows nothing of it: somebody
## met is left out of the crowd by the look that tells them apart (taken_people.gdshaderinc) and drawn here
## with the crowd's own mesh and paint, at an offset from where the city has them; once they have
## caught up with that place they are the crowd's again.
##
## Rust method called: nearest_agent_rows(). A frame costs the rows of the people drawn, once, and the
## MOST people met.
extends Node3D

const DriveGround := preload("res://scripts/tools/drive_ground.gd")
const DriveObstacles := preload("res://scripts/tools/drive_obstacles.gd")

## Somebody was run into, at `mps`, the player going `way`.
signal struck(mps: float, way: Vector2)

enum Mover {CAR, SCOOTER, FOOT}

## How many can be met at once: the looks two global shader vectors hold.
const MOST := 8
const RADIUS_M := 0.25
const RIDER_RADIUS_M := 0.36
const SCOOTER_HALF_M := Vector2(0.62, 0.3)
# As circles to the scooter, whose own is about its middle, they reach out to its wheel.
const BEFORE_WHEEL_M := 0.25
const FOOT_RADIUS_M := 0.25
# People are read this far round the player, and this far for each m/s they go.
const NEAR_M := 14.0
const NEAR_S := 1.9
const NEAR_AT_MOST := 48
const FIGURES := 4
const ROW := 17
# The clips baked in `<figure>_vat_react.exr`, RATE rows a second, each one row more than its length
# (tools/people/reactions.py CLIPS): the first row and the seconds.
const RATE := 15.0
const STUMBLE := Vector2(0, 1.0)
const FALL_FORWARD := Vector2(16, 3.6)
const FALL_BACK := Vector2(71, 3.6)
const JUMP := Vector2(126, 1.0)
const STARTLED := Vector2(142, 1.0)
const GESTURE := Vector2(158, 1.4)
const EASE_S := 0.12
# They see somebody come this long before, and those who look the other way later, but for a car's noise.
const NOTICE_S := {Mover.CAR: 1.5, Mover.SCOOTER: 1.2, Mover.FOOT: 0.6}
const LATE_S := 0.3
const HEARD_S := 0.7
# The share, by their look, of people on foot too deep in thought to look up.
const DREAMING := 0.3
# The room they want beside whoever passes.
const ROOM_M := 0.5
# From somebody faster than this they jump, at up to JUMP_MPS, when a hurried step would come too late.
const HURRIED_MPS := {Mover.CAR: 3.0, Mover.SCOOTER: 4.0, Mover.FOOT: 4.0}
const JUMP_MPS := 4.2
const JUMP_S := 0.48
# How fast they step aside, by the time there is, how soon they are at that pace and stop from it, and what
# they need to see what comes.
const ASIDE_MPS := Vector2(1.1, 2.4)
const ASIDE_MSS := 7.0
const REACT_S := 0.12
# Nobody jumps for the last bit.
const LAST_STEP_M := 0.55
# Out of a fast one's way they stand and look after it this long.
const LOOK_AFTER_S := Vector2(0.4, 1.1)
# How hard they are run into: from here a stumble, from there a fall.
const STUMBLE_MPS := 1.2
const FALL_MPS := 3.6
# How fast they catch up with the city's idea of where they are.
const CATCH_UP_MPS := 1.6
const STRIDE_M := 1.35
# The player standing this near ahead of somebody is walked round.
const AHEAD_M := 1.5
const TURN_RATE := 10.0
# A vehicle standing in the way: how far off they stop, how long they look at it, the share of them
# with something to say, the room they leave walking round it and their pace there.
const STOP_M := 1.5
const LOOK_S := Vector2(0.5, 1.1)
const CROSS := 0.7
const ROUND_M := 0.35
const ROUND_MPS := 2.2
const SLOW_S := 0.35
# What a corner by a wall costs the way round, metres.
const WALLED_M := 40.0
const VOICE_M := 9.0
# The city's cars are told of somebody this far off their way.
const OFF_WAY_M := 0.6
const HIDDEN := Vector4(-1.0, -1.0, -1.0, -1.0)


class Person:
	var look := 0.0
	var bucket := 0
	var node: MultiMeshInstance3D
	# What they hold or ride, or null.
	var other: MultiMeshInstance3D
	var row := PackedFloat32Array()
	var home := Vector3.ZERO
	# Where that was a frame ago.
	var home_was := Vector2.ZERO
	var home_yaw := 0.0
	var home_phase := 0.0
	var size := 1.0
	var seen := true
	var at := Vector3.ZERO
	var yaw := 0.0
	var phase := 0.0
	# A clip, its seconds so far, or none; and what follows it.
	var clip := Vector2(-1.0, 0.0)
	var clip_s := 0.0
	var next: Array[Vector2] = []
	var share := 0.0
	var pushed := Vector2.ZERO
	var push_s := 0.0
	var push_long := 0.0
	# How far they still go sideways, and until when they keep to that side.
	var aside := Vector2.ZERO
	var aside_s := 0.0
	# The pace they want and have, and how long they look after whoever passed.
	var aside_mps := 0.0
	var step_mps := 0.0
	var after_s := 0.0
	var face := INF
	var sway := 0.0
	var sway_s := 0.0
	var stuck_s := 0.0
	var quiet_s := 0.0
	# What stands in their way: seconds they still look at it, how fast they came, and whether they are past
	# being surprised by it.
	var look_s := 0.0
	var came_mps := 0.0
	var resigned := false
	var shape := DriveObstacles.Shape.new()

	func rides() -> bool:
		return bucket >= FIGURES

	func is_down() -> bool:
		return (clip == FALL_FORWARD or clip == FALL_BACK) and clip_s < 2.2


var simulation_node: Node
var obstacles: DriveObstacles
## The vehicles of the player's that stand still, each [centre, along, across]: a Vector2 and its
## outline's two half axes.
var standing: Array[PackedVector2Array] = []

var _agents: Node
var _met: Dictionary[float, Person] = {}
var _clips: Array[Texture2D] = []
var _shapes: Array[DriveObstacles.Shape] = []
# How soon whoever `_threat` found is there.
var _due_s := INF
var _told := [HIDDEN, HIDDEN]


func _init(simulation: Node, solid: DriveObstacles) -> void:
	simulation_node = simulation
	obstacles = solid


## Reads the next figure's clips; true once all are there. For the frames before they are needed.
func prepare_clips(agents: Node) -> bool:
	_agents = agents
	if _agents == null or _clips.size() >= FIGURES:
		return true
	_clips.append(_agents._load_vat(_agents.CROWD_DIR + _agents.CROWD_FIGURES[_clips.size()] + "_vat_react.exr"))
	return _clips.size() >= FIGURES


## Everybody is the crowd's again.
func let_go() -> void:
	for person: Person in _met.values():
		_release(person)
	obstacles.people.clear()
	_tell()


## Those who lie or stand off the city's way for a while, as `set_player_scene` rows of `half` metres each way.
func off_way(half: float) -> PackedFloat32Array:
	var out := PackedFloat32Array()
	for person: Person in _met.values():
		if person.clip.x >= 0.0 and _flat(person.at).distance_to(_flat(person.home)) > OFF_WAY_M:
			var at := person.at.snappedf(0.5)
			out.append_array([at.x, at.y, at.z, 0.0, half, half])
	return out


## One frame. The player is at `at` as `mover`, points `heading`, goes `velocity`, `half` long and wide.
## Call it before they move.
func advance(delta: float, mover: Mover, at: Vector3, heading: float, velocity: Vector2, half: Vector2) -> void:
	if _clips.size() < FIGURES:
		return
	for person: Person in _met.values():
		person.seen = false
	var speed := velocity.length()
	var rows: PackedFloat32Array = simulation_node.nearest_agent_rows(_agents.walker_buffers, at,
		NEAR_M + NEAR_S * speed, NEAR_AT_MOST)
	var solid := 0
	var beside := BEFORE_WHEEL_M if mover == Mover.SCOOTER else 0.0
	for i in range(0, rows.size() - ROW + 1, ROW):
		var look := rows[i + 13]
		var person: Person = _met.get(look)
		if person != null:
			_read(person, rows, i)
		else:
			person = _meet(rows, i, mover, at, heading, velocity, half, delta)
		if mover != Mover.CAR and person == null and Vector2(rows[i + 3] - at.x, rows[i + 11] - at.z).length() < 3.0:
			solid = _stand(solid, Vector2(rows[i + 3], rows[i + 11]), rows[i + 7],
				(RIDER_RADIUS_M if rows[i + 16] >= FIGURES else RADIUS_M) + beside)
	for person: Person in _met.values():
		_go_on(person, delta, mover, at, heading, velocity, half)
		if mover != Mover.CAR and _met.has(person.look):
			solid = _stand(solid, _flat(person.at), person.at.y, _radius(person) + beside)
	_shapes.resize(maxi(_shapes.size(), solid))
	obstacles.people.assign(_shapes.slice(0, solid))
	_tell()


# Writes the `index`th solid circle; returns the next index.
func _stand(index: int, at: Vector2, y: float, radius: float) -> int:
	if index >= _shapes.size():
		_shapes.append(DriveObstacles.Shape.new())
	var shape := _shapes[index]
	shape.centre = at
	shape.reach = radius
	shape.base_y = y
	return index + 1


static func _radius(person: Person) -> float:
	return RIDER_RADIUS_M if person.rides() else RADIUS_M


# --- Meeting somebody -------------------------------------------------------------------------

# Takes over the person of row `i` if the player comes too near; null while they do not.
func _meet(rows: PackedFloat32Array, i: int, mover: Mover, at: Vector3, heading: float, velocity: Vector2,
		half: Vector2, delta: float) -> Person:
	var here := Vector3(rows[i + 3], rows[i + 7], rows[i + 11])
	if absf(here.y - at.y) > DriveObstacles.LEVEL_M or _met.size() >= MOST:
		return null
	var radius := RIDER_RADIUS_M if rows[i + 16] >= FIGURES else RADIUS_M
	var facing := Vector2(rows[i + 2], rows[i + 10]).normalized()
	var way := _threat(_flat(here), facing, rows[i + 13], radius, mover, at, velocity, half)
	var contact := _touch(_flat(here), radius, mover, at, heading, velocity, half, delta)
	var blocked := contact.is_empty() and way == Vector2.ZERO
	if blocked and _in_the_way(_flat(here), _flat(here) + facing * (STOP_M + radius), radius).is_empty():
		return null
	var person := _take(rows, i)
	if contact.is_empty() and not blocked:
		_dodge(person, way, mover, velocity)
	return person


# Which way, and how far, to go out of the player's way; zero while they pass clear. Who `knows` of the player
# already is not surprised again.
func _threat(here: Vector2, facing: Vector2, look: float, radius: float, mover: Mover, at: Vector3,
		velocity: Vector2, half: Vector2, knows := false) -> Vector2:
	_due_s = INF
	var speed := velocity.length()
	var to := here - _flat(at)
	var ahead := velocity / speed if speed > 0.4 else Vector2.ZERO
	if ahead != Vector2.ZERO:
		var along := to.dot(ahead)
		var side := Vector2(-ahead.y, ahead.x)
		var off := to.dot(side)
		var room := half.y + radius + ROOM_M * clampf(speed / 3.0, 0.4, 1.0)
		var need := room - absf(off)
		if along > 0.0 and need > 0.0:
			var notice: float = NOTICE_S[mover]
			if mover == Mover.CAR:
				# One deep in thought, or with their back to it, hears it later.
				if not knows and (facing.dot(ahead) > 0.3 or fposmod(look * 7919.0, 1.0) < DREAMING):
					notice = HEARD_S
				notice = maxf(notice, need / JUMP_MPS + 0.35)
			else:
				# Seen, heard from behind, or not at all.
				var away := not knows and facing.dot(ahead) > 0.3
				var dreams := not knows and fposmod(look * 7919.0, 1.0) < DREAMING
				notice = 0.0 if away and dreams else (LATE_S if away or dreams else notice)
			_due_s = maxf((along - half.x - radius) / speed, 0.0)
			if _due_s < notice:
				return side * (need + 0.15) * (1.0 if off >= 0.0 else -1.0)
	elif mover != Mover.CAR:
		# They come upon somebody who stands there.
		var along := -to.dot(facing)
		var side := Vector2(-facing.y, facing.x)
		var off := to.dot(side)
		var need := half.y + radius + 0.2 - absf(off)
		if along > 0.0 and along < AHEAD_M and need > 0.0:
			return side * (need + 0.05) * (1.0 if off >= 0.0 else -1.0)
	return Vector2.ZERO


# Whether the player would still pass over `home`: until then nobody who stepped aside goes back.
static func _still_comes(home: Vector2, radius: float, at: Vector3, velocity: Vector2, half: Vector2) -> bool:
	var speed := velocity.length()
	if speed < 0.4:
		return false
	var ahead := velocity / speed
	var to := home - _flat(at)
	var along := to.dot(ahead)
	return absf(to.cross(ahead)) < half.y + radius + ROOM_M and along > -half.x - radius and along < half.x + radius + speed * NEAR_S


# Where the player touches them in this frame: the way out and how deep, or empty.
func _touch(here: Vector2, radius: float, mover: Mover, at: Vector3, heading: float, velocity: Vector2,
		half: Vector2, delta: float) -> Dictionary:
	var centre := _flat(at) + velocity * delta
	var out := Vector2.ZERO
	var depth := 0.0
	if mover != Mover.FOOT:
		var ahead := Vector2(-sin(heading), -cos(heading))
		var side := Vector2(-ahead.y, ahead.x)
		var to := here - centre
		var local := Vector2(to.dot(ahead), to.dot(side))
		var near := local.clamp(-half, half)
		var away := local - near
		if away.length() >= radius:
			return {}
		if away.length() > 0.001:
			depth = radius - away.length()
			away = away.normalized()
		else:
			# Inside the outline: out over the nearer side.
			away = Vector2(0.0, 1.0 if local.y >= 0.0 else -1.0)
			depth = half.y - absf(local.y) + radius
		out = ahead * away.x + side * away.y
	else:
		var to := here - centre
		depth = radius + half.y + 0.04 - to.length()
		if depth <= 0.0:
			return {}
		out = to.normalized() if to.length() > 0.001 else Vector2.RIGHT
	return {"way": out, "depth": depth, "into": velocity.dot(out)}


func _take(rows: PackedFloat32Array, i: int) -> Person:
	var person := Person.new()
	person.look = rows[i + 13]
	person.bucket = int(rows[i + 16])
	_read(person, rows, i)
	person.at = person.home
	person.home_was = _flat(person.home)
	person.yaw = person.home_yaw
	person.phase = person.home_phase
	person.node = _copy(_agents.walker_mmis[person.bucket])
	person.node.material_override.set_shader_parameter("react_texture", _clips[person.bucket % FIGURES])
	var other: MultiMeshInstance3D = (_agents.bicycle_mmis if person.rides() else _agents.umbrella_mmis).get(person.bucket)
	if other != null:
		person.other = _copy(other)
		person.other.visible = other.visible
	_met[person.look] = person
	return person


# One of the crowd's nodes with one instance, painted as they are.
func _copy(of: MultiMeshInstance3D) -> MultiMeshInstance3D:
	var node := MultiMeshInstance3D.new()
	var one := MultiMesh.new()
	one.transform_format = MultiMesh.TRANSFORM_3D
	one.use_custom_data = true
	one.mesh = of.multimesh.mesh
	one.instance_count = 1
	node.multimesh = one
	node.material_override = of.material_override.duplicate()
	node.material_override.set_shader_parameter("met", true)
	# Arms and the way they lie reach past the standing mesh.
	node.extra_cull_margin = 2.0
	add_child(node)
	return node


func _release(person: Person) -> void:
	person.node.queue_free()
	if person.other != null:
		person.other.queue_free()
	_met.erase(person.look)


func _read(person: Person, rows: PackedFloat32Array, i: int) -> void:
	person.row = rows.slice(i, i + ROW - 1)
	person.home = Vector3(rows[i + 3], rows[i + 7], rows[i + 11])
	var facing := Vector2(rows[i + 2], rows[i + 10])
	person.size = Vector3(rows[i + 2], rows[i + 6], rows[i + 10]).length()
	person.home_yaw = atan2(facing.x, facing.y)
	person.home_phase = rows[i + 12]
	person.seen = true


# Tells the crowd whom to leave out.
func _tell() -> void:
	var looks: Array[float] = []
	looks.assign(_met.keys())
	while looks.size() < MOST:
		looks.append(-1.0)
	var told := [Vector4(looks[0], looks[1], looks[2], looks[3]), Vector4(looks[4], looks[5], looks[6], looks[7])]
	if told == _told:
		return
	_told = told
	RenderingServer.global_shader_parameter_set("taken_people_a", told[0])
	RenderingServer.global_shader_parameter_set("taken_people_b", told[1])


# --- What they do -----------------------------------------------------------------------------

# Out of the way by `way`: steps as quick as the time asks for, or a jump where steps come too late.
func _dodge(person: Person, way: Vector2, mover: Mover, velocity: Vector2) -> void:
	var speed := velocity.length()
	var pace := way.length() / maxf(_due_s - (REACT_S if person.aside_s <= 0.0 else 0.0), 0.01)
	if speed > HURRIED_MPS[mover] and pace > ASIDE_MPS.y and way.length() > LAST_STEP_M:
		if person.rides():
			_wobble(person, 0.22)
			person.pushed = way / JUMP_S
			person.push_long = JUMP_S
		else:
			_play(person, JUMP, _next_after_scare(person))
			person.pushed = way.limit_length(JUMP_MPS * JUMP_S) / JUMP_S
			person.push_long = JUMP_S
		person.push_s = person.push_long
		person.face = atan2(-velocity.x, -velocity.y)
		_call_out(person)
		return
	person.aside = way
	person.aside_s = 0.7
	person.aside_mps = clampf(pace * 1.25, ASIDE_MPS.x, ASIDE_MPS.y)
	if speed > HURRIED_MPS[mover]:
		person.after_s = lerpf(LOOK_AFTER_S.x, LOOK_AFTER_S.y, fposmod(person.look * 619.0, 1.0))


# Run into along `way` at `mps`.
func _knock(person: Person, mover: Mover, way: Vector2, mps: float) -> void:
	person.aside_s = 0.0
	person.after_s = 0.0
	var facing := Vector2(sin(person.yaw), cos(person.yaw))
	var from_behind := facing.dot(way) > 0.0
	if person.rides():
		_wobble(person, clampf(mps * 0.09, 0.16, 0.5))
		person.pushed = way * clampf(mps * 0.35, 0.5, 1.6)
		person.push_long = 0.5
	elif mover == Mover.CAR and mps > FALL_MPS:
		# Nobody goes under a car: they leap off its bonnet.
		_play(person, JUMP, [GESTURE])
		person.pushed = way * JUMP_MPS
		person.push_long = JUMP_S
		person.face = atan2(-way.x, -way.y)
	elif mover != Mover.CAR and mps > FALL_MPS:
		_play(person, FALL_FORWARD if from_behind else FALL_BACK, [GESTURE])
		person.pushed = way * clampf(mps * 0.4, 1.4, 2.6)
		person.push_long = 0.55
		person.face = atan2(way.x, way.y) if from_behind else atan2(-way.x, -way.y)
	else:
		_play(person, STUMBLE if from_behind else STARTLED, [GESTURE])
		person.pushed = way * clampf(mps * 0.5, 0.7, 1.6)
		person.push_long = 0.45
		person.face = atan2(way.x, way.y) if from_behind else atan2(-way.x, -way.y)
	person.push_s = person.push_long
	_call_out(person)


# Half of them have a word to say after a jump.
func _next_after_scare(person: Person) -> Array[Vector2]:
	var out: Array[Vector2] = []
	if fposmod(person.look * 631.0, 1.0) < 0.5:
		out.append(GESTURE)
	return out


func _play(person: Person, clip: Vector2, next: Array[Vector2]) -> void:
	person.clip = clip
	person.clip_s = 0.0
	person.next = next


func _wobble(person: Person, strength: float) -> void:
	person.sway = strength
	person.sway_s = 0.0


func _call_out(person: Person) -> void:
	if person.quiet_s > 0.0:
		return
	person.quiet_s = 3.0
	var sound := get_node_or_null("/root/Sound")
	if sound != null:
		var woman: bool = _agents.CROWD_FIGURES[person.bucket % FIGURES].begins_with("woman")
		sound.play_at("world.startled_woman" if woman else "world.startled_man", person.at + Vector3.UP * 1.55, 0.0, VOICE_M)


# --- What stands in the way -------------------------------------------------------------------

# The standing vehicle the way from `from` to `to` leads through, or empty.
func _in_the_way(from: Vector2, to: Vector2, radius: float) -> PackedVector2Array:
	for box in standing:
		if from.distance_to(box[0]) < 20.0 and _crosses(box, from, to, radius):
			return box
	return PackedVector2Array()


# Whether somebody `radius` wide going from `from` to `to` meets `box`.
static func _crosses(box: PackedVector2Array, from: Vector2, to: Vector2, radius: float) -> bool:
	var a := _in_box(box, from)
	var b := _in_box(box, to)
	var half := Vector2(box[1].length(), box[2].length()) + Vector2.ONE * radius
	# The part of the way between each pair of sides.
	var enter := 0.0
	var leave := 1.0
	for axis in 2:
		var way := b[axis] - a[axis]
		if absf(way) < 0.0001:
			if absf(a[axis]) >= half[axis]:
				return false
			continue
		var one := (-half[axis] - a[axis]) / way
		var other := (half[axis] - a[axis]) / way
		enter = maxf(enter, minf(one, other))
		leave = minf(leave, maxf(one, other))
	return enter < leave


static func _in_box(box: PackedVector2Array, at: Vector2) -> Vector2:
	return Vector2((at - box[0]).dot(box[1].normalized()), (at - box[0]).dot(box[2].normalized()))


# Where to go next from `here` on the shortest way round `box` to `goal`: a corner of the room round it.
# Four corners and at most two more to pass, so O(1).
func _round(box: PackedVector2Array, here: Vector2, goal: Vector2, radius: float, y: float) -> Vector2:
	var room := radius + ROUND_M
	var along := box[1] + box[1].normalized() * room
	var across := box[2] + box[2].normalized() * room
	var corners: Array[Vector2] = [box[0] + along + across, box[0] + along - across, box[0] - along - across, box[0] - along + across]
	var costs: Array[float] = []
	for corner in corners:
		costs.append(corner.distance_to(goal) if not _crosses(box, corner, goal, radius) else INF)
	for corner in 4:
		if not obstacles.hit(corners[corner], 0.2, y).is_empty():
			costs[corner] += WALLED_M
	# The corners that do not see the goal go by a neighbour that does.
	for turn in 2:
		for corner in 4:
			for next: int in [(corner + 1) % 4, (corner + 3) % 4]:
				costs[corner] = minf(costs[corner], costs[next] + corners[corner].distance_to(corners[next]))
	var best := goal
	var least := INF
	for corner in 4:
		var away := here.distance_to(corners[corner])
		if away < 0.05 or _crosses(box, here, corners[corner], radius):
			continue
		if away + costs[corner] < least:
			least = away + costs[corner]
			best = corners[corner]
	return best


# Somebody before `box`: they stop, look at it, say what they think, and then go round it. Returns where
# they are after `delta`; `home` and `step` are the city's place for them and how far that went.
func _by_vehicle(person: Person, box: PackedVector2Array, here: Vector2, home: Vector2, step: Vector2, delta: float) -> Vector2:
	var radius := _radius(person)
	if not person.resigned:
		person.resigned = true
		person.came_mps = minf(step.length() / maxf(delta, 0.001), 2.0)
		if not person.rides() and not _crosses(box, here, here, radius + 0.1):
			person.look_s = lerpf(LOOK_S.x, LOOK_S.y, fposmod(person.look * 211.0, 1.0))
	if person.look_s > 0.0:
		person.look_s -= delta
		person.face = atan2(box[0].x - here.x, box[0].y - here.y)
		if person.look_s <= 0.0 and fposmod(person.look * 977.0, 1.0) < CROSS:
			_play(person, GESTURE, [])
		person.came_mps = move_toward(person.came_mps, 0.0, 2.0 * delta / SLOW_S)
		var on := Vector2(sin(person.home_yaw), cos(person.home_yaw)) * person.came_mps * delta
		return here if _crosses(box, here, here + on, radius + 0.1) else here + on
	# The city's place may be inside it: they are bound for where that comes out.
	var goal := home
	var ahead := Vector2(sin(person.home_yaw), cos(person.home_yaw))
	var most := ceili((box[1].length() + box[2].length() + radius) * 4.0)
	for i in most:
		if not _crosses(box, goal, goal, radius + 0.05):
			break
		goal += ahead * 0.5
	var to := _round(box, here, goal, radius, person.at.y) if _crosses(box, here, goal, radius) else goal
	return here.move_toward(to, maxf(ROUND_MPS * delta, step.length() * 1.5))


# --- One of them, one frame -------------------------------------------------------------------

func _go_on(person: Person, delta: float, mover: Mover, at: Vector3, heading: float, velocity: Vector2, half: Vector2) -> void:
	person.quiet_s = maxf(person.quiet_s - delta, 0.0)
	var here := _flat(person.at)
	var home := _flat(person.home)
	# Where they are bound: on with the city's way, or back to it.
	var facing := here.direction_to(home) if here.distance_to(home) > 0.8 else Vector2(sin(person.home_yaw), cos(person.home_yaw))
	var player := _flat(at)
	if absf(person.at.y - at.y) < DriveObstacles.LEVEL_M:
		var contact := _touch(here, _radius(person), mover, at, heading, velocity, half, delta)
		if not contact.is_empty():
			var into: float = contact["into"]
			if into > STUMBLE_MPS and person.push_s <= 0.0 and not person.is_down():
				# On and out to their side, so nobody lands on them.
				var on := velocity.normalized()
				var across := Vector2(-on.y, on.x)
				var side := signf((here - player).dot(across) + 0.001)
				var way: Vector2 = (on + across * side * 0.9).normalized() if mover != Mover.CAR else (on + contact["way"]).normalized()
				_knock(person, mover, way, into)
				struck.emit(into, velocity.normalized())
			elif person.clip.x < 0.0 and person.aside_s <= 0.0 and into > 0.1:
				var way := _threat(here, facing, person.look, _radius(person), mover, at, velocity, half)
				_dodge(person, way if way != Vector2.ZERO else (contact["way"] as Vector2) * 0.5, mover, velocity.limit_length(1.0))
			if mover == Mover.CAR:
				# A car does not wait for them to be out of its way.
				here += (contact["way"] as Vector2) * contact["depth"]
		elif person.clip.x < 0.0 and person.push_s <= 0.0 and person.sway <= 0.0:
			var knows := person.aside_s > 0.0 or person.after_s > 0.0
			var way := _threat(here, facing, person.look, _radius(person), mover, at, velocity, half, knows)
			if way != Vector2.ZERO:
				_dodge(person, way, mover, velocity)
			elif knows and _still_comes(home, _radius(person), at, velocity, half):
				person.aside_s = maxf(person.aside_s, 0.2)
	var from := here
	var stands := false
	# On their way to where the city has them, or a little on from there.
	var blocking := _in_the_way(here, home, _radius(person))
	if blocking.is_empty():
		blocking = _in_the_way(here, home + Vector2(sin(person.home_yaw), cos(person.home_yaw)) * STOP_M, _radius(person))
	if blocking.is_empty() and here.distance_to(home) < 0.5:
		person.resigned = false
	if person.push_s > 0.0:
		# Fast at first.
		var part := minf(delta, person.push_s)
		here += person.pushed * part * (2.0 * person.push_s / person.push_long)
		person.push_s -= part
		stands = true
	elif person.clip.x >= 0.0:
		stands = true
	elif person.aside_s > 0.0:
		person.aside_s -= delta
		# Sideways, and on past the player.
		var side := person.aside.normalized()
		person.step_mps = move_toward(person.step_mps,
			minf(person.aside_mps, sqrt(2.0 * ASIDE_MSS * person.aside.length())), ASIDE_MSS * delta)
		var step := person.aside.limit_length(person.step_mps * delta)
		var on := home - person.home_was + (home - here).limit_length(CATCH_UP_MPS * delta)
		person.aside -= step
		here += step + on - side * on.dot(side)
	elif person.sway > 0.0 and person.sway_s < 0.9:
		stands = true
	elif person.after_s > 0.0 and not person.rides():
		person.after_s -= delta
	elif not blocking.is_empty():
		here = _by_vehicle(person, blocking, here, home, home - person.home_was, delta)
	else:
		person.look_s = 0.0
		var off := here - home
		here = home + off.move_toward(Vector2.ZERO, maxf(CATCH_UP_MPS * delta, home.distance_to(person.home_was) * 1.5))
	person.home_was = home
	if person.aside_s <= 0.0:
		person.step_mps = 0.0
	if not stands and mover != Mover.CAR:
		# Round the player, never through.
		var contact := _touch(here, _radius(person), mover, at, heading, Vector2.ZERO, half, delta)
		if not contact.is_empty():
			here += (contact["way"] as Vector2) * contact["depth"]
	here = _past_walls(person, from, here, delta)
	var moved := here - from
	var pace := moved.length() / delta if delta > 0.0 else 0.0
	# Where they look: as they walk, or at whoever did that.
	var wanted := person.home_yaw
	if person.look_s > 0.0:
		wanted = person.face
	elif person.after_s > 0.0 and person.aside_s <= 0.0 and person.clip.x < 0.0 and not person.rides():
		wanted = atan2(player.x - here.x, player.y - here.y)
	elif person.next.is_empty() and person.clip.x < 0.0 and pace > 0.35 and here.distance_to(home) > 0.12:
		wanted = atan2(moved.x, moved.y)
	elif person.clip == GESTURE:
		wanted = atan2(player.x - here.x, player.y - here.y)
	elif person.clip.x >= 0.0 and is_finite(person.face):
		wanted = person.face
	elif person.rides() and stands:
		wanted = person.yaw
	person.yaw = lerp_angle(person.yaw, wanted, 1.0 - exp(-TURN_RATE * delta))
	var ground := DriveGround.height(simulation_node, here, person.at.y)
	var y := lerpf(ground, person.home.y, 1.0 - smoothstep(0.1, 0.8, here.distance_to(home)))
	person.at = Vector3(here.x, lerpf(person.at.y, y, 1.0 - exp(-14.0 * delta)), here.y)
	_animate(person, delta, pace, stands)
	var near := here.distance_to(home)
	if near < 0.03 and (blocking.is_empty() or not person.seen) and person.clip.x < 0.0 and person.push_s <= 0.0 and person.aside_s <= 0.0 and person.after_s <= 0.0 and person.share <= 0.0 \
			and (person.sway <= 0.0) and (not person.seen or (absf(angle_difference(person.yaw, person.home_yaw)) < 0.06
			and absf(_phase_off(person)) < 0.03)):
		_release(person)
		return
	_draw(person)


# Round what is solid, but not for ever: the city's way itself leads through a gate or a door.
func _past_walls(person: Person, from: Vector2, to: Vector2, delta: float) -> Vector2:
	if person.stuck_s > 2.5:
		if from.distance_to(_flat(person.home)) < 0.1:
			person.stuck_s = 0.0
		return to
	var people := obstacles.people
	obstacles.people = []
	var out := to
	for push in 3:
		var contact := obstacles.hit(out, 0.2, person.at.y)
		if contact.is_empty() or contact.shape.is_car:
			break
		out += contact.normal * (contact.depth + 0.001)
	obstacles.people = people
	person.stuck_s = person.stuck_s + delta if out.distance_to(to) > 0.02 else maxf(person.stuck_s - delta, 0.0)
	return out


func _phase_off(person: Person) -> float:
	return fposmod(person.home_phase - person.phase + 0.5, 1.0) - 0.5


func _animate(person: Person, delta: float, pace: float, stands: bool) -> void:
	if person.sway > 0.0:
		person.sway_s += delta
		if person.sway_s > 1.6:
			person.sway = 0.0
	if person.clip.x >= 0.0:
		person.clip_s += delta
		if person.clip_s >= person.clip.y:
			person.clip = Vector2(-1.0, 0.0)
			if not person.next.is_empty():
				_play(person, person.next.pop_front(), person.next)
	var shows := person.clip.x >= 0.0
	person.share = move_toward(person.share, 1.0 if shows else 0.0, delta / EASE_S)
	if stands:
		return
	# The legs keep time with the ground they cover, and in the end with the crowd's.
	if not person.rides() and person.at.distance_to(person.home) > 0.25:
		person.phase = fposmod(person.phase + pace * delta / (STRIDE_M * person.size), 1.0)
		if pace < 0.1:
			# Standing, the feet come together, as they are a quarter of a stride after each lands.
			var apart := fposmod(person.phase, 0.5) - 0.25
			person.phase -= clampf(apart, -delta, delta)
	else:
		var off := _phase_off(person)
		person.phase = fposmod(person.home_phase - move_toward(off, 0.0, delta * 1.2), 1.0)


func _draw(person: Person) -> void:
	var basis := Basis(Vector3.UP, person.yaw).scaled(Vector3.ONE * person.size)
	if person.sway > 0.0:
		var lean := person.sway * sin(person.sway_s * 9.0) * exp(-person.sway_s * 2.2)
		basis = basis * Basis(Vector3.BACK, lean)
	var place := Transform3D(basis, person.at)
	_write(person.node, place, person)
	var material: ShaderMaterial = person.node.material_override
	var down := 0.0
	var pitch := 0.0
	if person.clip.x >= 0.0:
		var row := minf(person.clip_s * RATE, roundf(person.clip.y * RATE))
		material.set_shader_parameter("react_row", person.clip.x + row)
		if person.clip == FALL_FORWARD:
			down = smoothstep(0.15, 0.5, person.clip_s) * (1.0 - smoothstep(1.2, 2.4, person.clip_s))
			pitch = down * 1.5
		elif person.clip == FALL_BACK:
			down = smoothstep(0.15, 0.5, person.clip_s) * (1.0 - smoothstep(1.4, 2.4, person.clip_s))
			pitch = down * -0.4
	material.set_shader_parameter("react_share", smoothstep(0.0, 1.0, person.share))
	material.set_shader_parameter("shape_share", 1.0 - 0.8 * down)
	material.set_shader_parameter("react_pitch", pitch)
	if person.other == null:
		return
	if not person.rides():
		# The umbrella tips out of the hand, lies beside them and is taken up again.
		var tipped := smoothstep(0.0, 1.0, person.share) * (0.0 if person.clip == GESTURE else 1.0)
		var grip := Vector3(-0.15, 1.05, 0.3)
		place = place * Transform3D(Basis(Vector3.BACK, 1.75 * tipped),
			grip + Vector3(-0.35, -0.62, 0.0) * tipped - Basis(Vector3.BACK, 1.75 * tipped) * grip)
	_write(person.other, place, person)


func _write(node: MultiMeshInstance3D, place: Transform3D, person: Person) -> void:
	node.multimesh.set_instance_transform(0, place)
	# Who waits in a line stands there (pedestrian_walk.gdshader), and walks on being sent off.
	var stands := floorf(floorf(person.home_phase) * (1.0 - smoothstep(0.05, 0.25, person.at.distance_to(person.home))))
	node.multimesh.set_instance_custom_data(0, Color(fposmod(person.phase, 1.0) + stands, person.look, person.row[14], person.row[15]))


static func _flat(point: Vector3) -> Vector2:
	return Vector2(point.x, point.z)
