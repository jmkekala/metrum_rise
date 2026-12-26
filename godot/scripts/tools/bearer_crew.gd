# SPDX-License-Identifier: GPL-3.0-or-later

## The hearse's two bearers, its driver and the one beside them, and the coffin (docs/vehicles.md "The
## hearse"). They get out by the front doors, walk to the home and in, and carry the coffin out and onto the
## deck; at the cemetery they carry it in by the door. The way is found and followed as the medics'
## (medic_crew.gd); the coffin is carried, and each bearer has a way of their own while their hands are free.
extends "res://scripts/tools/medic_crew.gd"

const Facts := preload("res://scripts/tools/hearse_facts.gd")
const DriverSeat := preload("res://scripts/tools/driver_seat.gd")
const LooseCoffin := preload("res://scripts/tools/loose_coffin.gd")
const Coffin := preload("res://assets/models/coffin/coffin.glb")

enum Stage { SEATED, SEEKING, GETTING_OUT, WALKING, INSIDE, LIFTING, CARRYING, GETTING_IN, SEEKING_IN, GETTING_OUT_AGAIN, TO_REAR, CARRYING_IN, GONE }

const WALK_MPS := 2.6
const CARRY_MPS := 1.9
const INSIDE_S := 1.0
# How long a door fades one of them in or out.
const DOOR_FADE_M := 0.5
# One goes after the other to the door.
const APART_M := 1.1
# At the rear: a bearer has no room nearer than this behind the middle, and steps aside so far.
const REAR_Z := 3.35
const ASIDE_M := 0.86
# How far the coffin's middle is from where it rests as it rises to the deck's height.
const RISES_FROM_M := 3.8
const RISEN_M := 2.7
# From so far on it is clear of the tailgate, which can shut.
const CLEAR_M := 5.8
const REACH_BOW := 0.30
# Lifting it off the street: how long, how low they bow, and how far aside one passes it.
const LIFTING_S := 1.4
const LIFT_BOW := 0.62
const PASS_M := 0.85
const PARTNER := 0
const DRIVER := 1
const CLOTHES: Dictionary[String, Color] = {"top": Color(0.105, 0.11, 0.125), "trousers": Color(0.10, 0.105, 0.12),
	"layer": Color(0.90, 0.90, 0.88), "shoes": Color(0.05, 0.05, 0.05), "sole": Color(0.05, 0.05, 0.05), "trim": Color(0.04, 0.04, 0.045)}
const LOOKS: Array[Dictionary] = [{"hair": Color(0.25, 0.17, 0.12), "skin": Color(0.88, 0.70, 0.61)},
	{"hair": Color(0.12, 0.10, 0.09), "skin": Color(0.80, 0.61, 0.50)}]


## One of the two.
class Bearer:
	var figure: WalkerFigure
	var seat := DriverSeat.new()
	var is_seated := true
	var is_inside := false
	var at := Vector3.ZERO
	var facing := 0.0
	var phase := 0.26
	var pace := 0.0
	# The way on foot with free hands, and where on it.
	var line := PackedVector3Array()
	var next := 0
	var bow := 0.0

	func left_m() -> float:
		var sum := 0.0
		var from := at
		for i in range(next, line.size()):
			sum += Vector2(line[i].x - from.x, line[i].z - from.z).length()
			from = line[i]
		return sum


var stage := Stage.SEATED
## How far the tailgate is open, by the owner.
var gate_open := 0.0

var _bearers: Array[Bearer] = []
var _coffin: Node3D
var _coffin_parts: Array[GeometryInstance3D] = []
var _has_coffin := false
var _inside_s := 0.0
# Thrown out by a crash, until it is lifted; and whether it is fetched from there.
var _loose: LooseCoffin
var _is_in_street := false
var _way_to_door := PackedVector3Array()
var _seek_from := Vector3.ZERO


func _ready() -> void:
	for look in LOOKS:
		var bearer := Bearer.new()
		bearer.figure = WalkerFigure.new("bearer", CLOTHES.merged(look))
		bearer.figure.visible = false
		add_child(bearer.figure)
		_bearers.append(bearer)
	_coffin = Coffin.instantiate()
	add_child(_coffin)
	_coffin.visible = false
	for part: GeometryInstance3D in _coffin.find_children("*", "GeometryInstance3D", true, false):
		_coffin_parts.append(part)
	visible = true


## They fetch the coffin from the end of `way`, which leads from the kerb to a home's door. `no_way`
## is set where they cannot get there on foot.
func fetch_from(way: PackedVector3Array, keep_off: Array[FootWay.KeepOff], detour: float) -> void:
	_way_to_door = way
	_is_in_street = false
	_begin(way[0], keep_off, detour)
	stage = Stage.SEEKING


## They carry the coffin in by the end of `way`, from the kerb to the cemetery's door.
func carry_in(way: PackedVector3Array, keep_off: Array[FootWay.KeepOff], detour: float) -> void:
	_way_to_door = way
	_is_in_street = false
	_begin(way[0], keep_off, detour)
	stage = Stage.SEEKING_IN


## A crash throws the coffin out over the deck's edge at `mps`, turning by `spin`, rad/s.
func throw_coffin(hearse: Transform3D, mps: float, spin: float) -> void:
	_has_coffin = false
	_loose = LooseCoffin.new(_simulation, _obstacles, hearse, mps, spin)


## Where the coffin lies that a crash threw out; `Vector3.INF` where there is none.
func loose_at() -> Vector3:
	return _loose.at.origin if _loose != null else Vector3.INF


func has_come_to_rest() -> bool:
	return _loose != null and _loose.is_still()


## They fetch the coffin that lies in the street.
func fetch_loose(keep_off: Array[FootWay.KeepOff], detour: float) -> void:
	_way_to_door = PackedVector3Array([_loose.at.origin])
	_is_in_street = true
	_begin(_loose.at.origin, keep_off, detour)
	stage = Stage.SEEKING


func _begin(from: Vector3, keep_off: Array[FootWay.KeepOff], detour: float) -> void:
	_doors = bay.doors()
	_keep_off = keep_off
	_detour = detour
	no_way = false
	no_room = false
	_is_new_place = true
	_begin_search(from)


## Both sit in the hearse again, with the coffin in it or without.
func sit(has_coffin: bool) -> void:
	stage = Stage.SEATED
	_way = null
	no_way = false
	_loose = null
	_has_coffin = has_coffin
	for bearer in _bearers:
		bearer.is_seated = true
		bearer.seat.clear()
		bearer.figure.fade(0.0)


## Whether the driver's own seat is empty.
func driver_is_out() -> bool:
	return not _bearers.is_empty() and not _bearers[DRIVER].is_seated


## How far the door on each side is open, the driver's first.
func doors() -> Vector2:
	return Vector2.ZERO if _bearers.is_empty() else Vector2(_bearers[DRIVER].seat.open, _bearers[PARTNER].seat.open)


## Whether the hearse has to stand: its driver is out, or the coffin is not clear of it.
func holds_hearse() -> bool:
	return stage in [Stage.GETTING_OUT, Stage.WALKING, Stage.INSIDE, Stage.LIFTING, Stage.CARRYING, Stage.GETTING_IN, Stage.GETTING_OUT_AGAIN, Stage.TO_REAR] \
		or stage == Stage.CARRYING_IN and (_from_rest() < CLEAR_M or gate_open > 0.02)


func wants_gate() -> bool:
	return _loose != null or stage in [Stage.WALKING, Stage.INSIDE, Stage.CARRYING, Stage.TO_REAR] \
		or stage == Stage.CARRYING_IN and _from_rest() < CLEAR_M


func has_coffin_aboard() -> bool:
	return stage == Stage.SEATED and _has_coffin


func is_gone() -> bool:
	return stage == Stage.GONE


## The coffin and whoever sits go with the hearse as it is drawn at `frame`.
func ride(frame: Transform3D) -> void:
	for i in 2:
		var bearer := _bearers[i]
		bearer.seat.use(_kind(i), frame, Facts.SIZE)
		if not bearer.is_seated:
			continue
		# The one at the wheel belongs to the hearse's own model.
		bearer.figure.visible = i == PARTNER
		if i == PARTNER:
			var seat: Vector2 = _kind(i)["seat"]
			bearer.figure.global_transform = frame * Transform3D(Basis(Vector3.UP, PI), Vector3(seat.x, 0.0, seat.y))
			bearer.figure.act(_kind(i)["clip"], 1.0)
	if _loose != null and stage != Stage.LIFTING:
		_coffin.visible = true
		_coffin.global_transform = _loose.at
		_fade_coffin(0.0)
	elif stage not in [Stage.LIFTING, Stage.CARRYING, Stage.CARRYING_IN]:
		_coffin.visible = _has_coffin
		if _has_coffin:
			_coffin.global_transform = frame * Transform3D(Basis.IDENTITY, Facts.COFFIN_REST)
			_fade_coffin(0.0)


static func _kind(i: int) -> Dictionary:
	return Facts.PARTNER if i == PARTNER else Facts.DRIVER


func advance(delta: float) -> void:
	if _loose != null:
		_loose.advance(delta)
	if stage > Stage.GETTING_OUT and stage not in [Stage.GETTING_IN, Stage.GETTING_OUT_AGAIN]:
		# The doors they left shut behind them.
		for bearer in _bearers:
			if not bearer.is_seated:
				bearer.seat.advance(delta, bearer.at, bearer.figure)
	match stage:
		Stage.SEEKING, Stage.SEEKING_IN:
			if not _search():
				return
			var line := _found()
			if line.is_empty():
				no_way = true
				stage = Stage.SEATED
				return
			# From the bay to the kerb, and by the building's own way to its door.
			line.reverse()
			line.append_array(_way_to_door.slice(1))
			_line = line
			_get_out()
		Stage.GETTING_OUT, Stage.GETTING_OUT_AGAIN:
			var are_out := true
			for bearer in _bearers:
				if bearer.is_seated:
					are_out = false
					if bearer.seat.advance(delta, bearer.at, bearer.figure):
						bearer.is_seated = false
						bearer.facing = bay.at.basis.get_euler().y
					else:
						bearer.seat.draw(bearer.figure)
						continue
				bearer.seat.advance(delta, bearer.at, bearer.figure)
				_stand(bearer, delta)
			if are_out:
				_set_off()
		Stage.WALKING:
			for i in 2:
				var other := _bearers[1 - i]
				var bearer := _bearers[i]
				if bearer.is_inside:
					continue
				# Whoever is nearer goes first.
				var behind := bearer.left_m() - other.left_m()
				var waits := not other.is_inside and (behind > 0.0 or behind == 0.0 and i == DRIVER) and behind < APART_M
				_walk(bearer, delta, 0.0 if waits else WALK_MPS)
				var left := bearer.left_m()
				bearer.figure.fade(0.0 if _is_in_street else 1.0 - clampf(left / DOOR_FADE_M, 0.0, 1.0))
				if bearer.next >= bearer.line.size():
					bearer.is_inside = true
					bearer.figure.visible = _is_in_street
			if _is_in_street:
				for bearer in _bearers:
					if bearer.is_inside:
						_walk(bearer, delta, 0.0)
			if _bearers.all(func(bearer: Bearer) -> bool: return bearer.is_inside):
				_inside_s = 0.0
				if _is_in_street:
					var line := _line.duplicate()
					line.reverse()
					_begin_carry(line, Stage.LIFTING, 0.0)
				else:
					stage = Stage.INSIDE
		Stage.INSIDE:
			_inside_s += delta
			if _inside_s >= INSIDE_S:
				var line := _line.duplicate()
				line.reverse()
				_begin_carry(line, Stage.CARRYING, -Facts.COFFIN_HALF_M)
		Stage.LIFTING:
			_inside_s += delta
			_lift_loose(delta, minf(_inside_s / LIFTING_S, 1.0))
		Stage.CARRYING:
			_travel(delta, CARRY_MPS, _along[-1])
			_draw_carried(delta)
			if _far >= _along[-1] - 0.01:
				_has_coffin = true
				stage = Stage.GETTING_IN
				for bearer in _bearers:
					bearer.seat.come(bearer.at)
		Stage.GETTING_IN:
			_get_in(delta)
		Stage.TO_REAR:
			var are_there := true
			for bearer in _bearers:
				_walk(bearer, delta, WALK_MPS)
				are_there = are_there and bearer.next >= bearer.line.size()
			if are_there and gate_open >= 0.95:
				_has_coffin = false
				_begin_carry(_line, Stage.CARRYING_IN, 0.0)
		Stage.CARRYING_IN:
			_travel(delta, CARRY_MPS, INF)
			_draw_carried(delta)
			if _far > _along[-1] + Facts.BEHIND_M + DOOR_FADE_M:
				stage = Stage.GONE
				_coffin.visible = false
				for bearer in _bearers:
					bearer.figure.visible = false


func _get_out() -> void:
	stage = Stage.GETTING_OUT if stage == Stage.SEEKING else Stage.GETTING_OUT_AGAIN
	for i in 2:
		var bearer := _bearers[i]
		bearer.seat.use(_kind(i), bay.at, Facts.SIZE)
		var beside := bearer.seat.beside()
		beside.y = _floor(beside, beside.y)
		bearer.at = beside
		bearer.figure.visible = true
		bearer.figure.fade(0.0)
		bearer.seat.leave(beside)


# Round the rear corner on their own side, then to the home's door, or to the coffin.
func _set_off() -> void:
	var to_home := stage == Stage.GETTING_OUT
	for i in 2:
		var bearer := _bearers[i]
		var side := 1.0 if i == PARTNER else -1.0
		bearer.line = PackedVector3Array([bay.at * Vector3(side * 1.65, 0.0, -0.05), bay.at * Vector3(side * 1.65, 0.0, 3.5)])
		if to_home:
			bearer.line.append(bay.at * Vector3(side * 1.1, 0.0, 4.6))
			# _line begins in the bay and at its edge.
			bearer.line.append_array(_line.slice(3))
			if _is_in_street:
				_end_at_coffin(bearer, i == PARTNER)
		else:
			bearer.line.append(bay.at * (_aside(0.0) if i == PARTNER else Vector3(0.0, 0.0, REAR_Z)))
		bearer.next = 0
		bearer.is_inside = false
	stage = Stage.WALKING if to_home else Stage.TO_REAR


# The last of the way to the coffin in the street: the partner to its near end, the driver past it to the
# far one, as they will carry it.
func _end_at_coffin(bearer: Bearer, is_near: bool) -> void:
	var lies := _loose.at.origin
	var to_hearse := _line[-2] - _line[-1]
	to_hearse.y = 0.0
	to_hearse = to_hearse.normalized()
	if bearer.line[-1].distance_to(lies) < Facts.AHEAD_M:
		bearer.line.remove_at(bearer.line.size() - 1)
	if is_near:
		bearer.line.append(lies + to_hearse * Facts.AHEAD_M)
		return
	var side := Vector3(-to_hearse.z, 0.0, to_hearse.x) * PASS_M
	bearer.line.append_array([lies + to_hearse * 1.6 + side, lies - to_hearse * 1.2 + side, lies - to_hearse * Facts.BEHIND_M])


# Both bow to it, and it comes up between them, turning to the way they will go.
func _lift_loose(delta: float, share: float) -> void:
	var up := smoothstep(0.35, 1.0, share)
	for i in 2:
		var bearer := _bearers[i]
		bearer.pace = 0.0
		bearer.facing = lerp_angle(bearer.facing, _yaw, 1.0 - exp(-7.0 * delta))
		bearer.bow = LIFT_BOW * sin(PI * minf(share * 1.05, 1.0))
		_stand(bearer, delta, (-1 if i == PARTNER else 2) if share > 0.3 else 0)
	var lay := _loose.at
	var raised := lay.origin.lerp(Vector3(_at.x, _floor(_at, _at.y) + Facts.CARRIED_M, _at.z), up)
	# Either end may be the foremost: it takes the shorter turn.
	var from := lay.basis.get_euler().y
	if absf(angle_difference(from, _yaw)) > PI * 0.5:
		from += PI
	_coffin.visible = true
	_coffin.global_transform = Transform3D(Basis(Vector3.UP, lerp_angle(from, _yaw, up)), raised)
	if share >= 1.0:
		_loose = null
		for bearer in _bearers:
			bearer.bow = 0.0
		stage = Stage.CARRYING


# Along the bearer's own line.
func _walk(bearer: Bearer, delta: float, mps: float) -> void:
	bearer.pace = lerpf(bearer.pace, mps, 1.0 - exp(-6.0 * delta))
	var step := bearer.pace * delta
	while bearer.next < bearer.line.size() and step > 0.0:
		var to := bearer.line[bearer.next] - bearer.at
		to.y = 0.0
		var far := to.length()
		if far > 0.01:
			bearer.facing = lerp_angle(bearer.facing, _yaw_of(to), 1.0 - exp(-9.0 * delta))
		if far > step:
			bearer.at += to / far * step
			break
		step -= far
		bearer.at = Vector3(bearer.line[bearer.next].x, bearer.at.y, bearer.line[bearer.next].z)
		bearer.next += 1
	if bearer.next >= bearer.line.size():
		bearer.pace = 0.0
		bearer.facing = lerp_angle(bearer.facing, bay.at.basis.get_euler().y, 1.0 - exp(-6.0 * delta))
	bearer.at.y = _floor(bearer.at, bearer.at.y)
	_stand(bearer, delta)


func _stand(bearer: Bearer, delta: float, hold := 0) -> void:
	var walking := minf(bearer.pace / WalkerBody.WALK_MPS, 1.0)
	bearer.phase = fposmod(bearer.phase + bearer.pace * delta / bearer.figure.stride_m(maxf(walking, WalkerBody.SLOW_REACH), 0.0), 1.0)
	bearer.figure.global_transform = Transform3D(Basis(Vector3.UP, bearer.facing + PI), bearer.at)
	bearer.figure.pose(delta, bearer.phase, walking, 0.0, 0.0, 0.0, hold, bearer.bow)


func _get_in(delta: float) -> void:
	var are_in := true
	for bearer in _bearers:
		bearer.bow = move_toward(bearer.bow, 0.0, BOW_RATE * delta)
		if bearer.is_seated:
			# The door shuts behind them.
			bearer.seat.advance(delta, bearer.at, bearer.figure)
			are_in = are_in and bearer.seat.open <= 0.0
			continue
		are_in = false
		if not bearer.seat.holds_figure():
			var way := bearer.seat.way(bearer.at)
			bearer.pace = lerpf(bearer.pace, way.length() * WALK_MPS, 1.0 - exp(-6.0 * delta))
			bearer.at += Vector3(way.x, 0.0, way.y) * WALK_MPS * delta
			bearer.at.y = _floor(bearer.at, bearer.at.y)
			var ahead := _yaw_of(Vector3(way.x, 0.0, way.y)) if way != Vector2.ZERO else bay.at.basis.get_euler().y
			bearer.facing = lerp_angle(bearer.facing, ahead, 1.0 - exp(-9.0 * delta))
			_stand(bearer, delta)
		if bearer.seat.advance(delta, bearer.at, bearer.figure):
			bearer.is_seated = true
			bearer.pace = 0.0
		bearer.seat.draw(bearer.figure)
	if are_in and gate_open <= 0.02:
		stage = Stage.SEATED


# --- Carrying --------------------------------------------------------------------------------

func _begin_carry(line: PackedVector3Array, how: Stage, from: float) -> void:
	_measure(line)
	_far = from
	_pace = 0.0
	_at = _on_line(_far)
	_at.y = _floor(_at, line[0].y)
	_yaw = _yaw_of(_ahead())
	stage = how
	for bearer in _bearers:
		bearer.is_inside = false


# How far along its way the coffin is from its rest on the deck.
func _from_rest() -> float:
	return _along[-1] - _far if stage == Stage.CARRYING else _far


# Where the partner stands whose end of the coffin is `base_z` behind the hearse's middle: beside it, once
# there is no room before it. In the bay's frame.
static func _aside(base_z: float) -> Vector3:
	return Vector3(ASIDE_M * smoothstep(0.0, 1.0, REAR_Z + 0.25 - base_z), 0.0, maxf(base_z, REAR_Z))


func _draw_carried(delta: float) -> void:
	var loads := stage == Stage.CARRYING
	var forward := Vector3(-sin(_yaw), 0.0, -cos(_yaw))
	var rest := _from_rest()
	var by_rear := rest < CLEAR_M
	var up := 1.0 - smoothstep(RISEN_M, RISES_FROM_M, rest)
	for i in 2:
		var bearer := _bearers[i]
		# The partner is at the end that is in the hearse first and out of it last.
		var leads := (i == PARTNER) == loads
		var along := Facts.AHEAD_M if leads else -Facts.BEHIND_M
		var at := _at + forward * along
		var base := bay.at.affine_inverse() * at
		var has_room := not by_rear or base.z > REAR_Z + 0.25
		var lets_go := i == PARTNER and not has_room and base.z < REAR_Z - 0.1
		if not has_room:
			var room := _aside(base.z)
			at = bay.at * Vector3(base.x + (room.x if i == PARTNER else 0.0), 0.0, room.z)
		at.y = _floor(at, _at.y)
		var walked := Vector2(at.x - bearer.at.x, at.z - bearer.at.z).length()
		bearer.at = at
		bearer.pace = lerpf(bearer.pace, minf(walked / delta, WALK_MPS) if delta > 0.0 and walked < 1.0 else 0.0, 1.0 - exp(-8.0 * delta))
		bearer.facing = lerp_angle(bearer.facing, _yaw_of(_at - at) if lets_go else _yaw, 1.0 - exp(-8.0 * delta))
		# The one who pushes it in reaches after it.
		var stretch := clampf((REAR_Z - base.z) / 0.3, 0.0, 1.0) if loads and not has_room and i == DRIVER else 0.0
		bearer.bow = move_toward(bearer.bow, REACH_BOW * stretch, BOW_RATE * delta)
		var done := _far + along
		bearer.figure.visible = _is_in_street or done > 0.0 if loads else done < _along[-1]
		bearer.figure.fade(_door_fade(done))
		_stand(bearer, delta, 0 if lets_go else -1 if leads else 2)
	var slope := _bearers[PARTNER].at - _bearers[DRIVER].at
	var tilt := clampf(slope.y / maxf(Vector2(slope.x, slope.z).length(), 1.0), -0.5, 0.5) * (1.0 - up)
	var turned := Basis(Vector3.UP, _yaw) * Basis(Vector3.RIGHT, atan(tilt) * (1.0 if loads else -1.0))
	var under := lerpf(_floor(_at, _at.y) + Facts.CARRIED_M, (bay.at * Facts.COFFIN_REST).y, up)
	_coffin.global_transform = Transform3D(turned, Vector3(_at.x, under, _at.z))
	_coffin.visible = _is_in_street or _far > 0.0 if loads else _far < _along[-1]
	_fade_coffin(_door_fade(_far))


# How much of what is `along` the way the building's door hides: gone in it, whole a little before.
func _door_fade(along: float) -> float:
	if _is_in_street:
		return 0.0
	var from_door := along if stage == Stage.CARRYING else _along[-1] - along
	return 1.0 - clampf(from_door / DOOR_FADE_M, 0.0, 1.0)


func _fade_coffin(share: float) -> void:
	for part in _coffin_parts:
		part.transparency = share
