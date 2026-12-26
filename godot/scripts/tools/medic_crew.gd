# SPDX-License-Identifier: GPL-3.0-or-later

## Two medics and their stretcher (docs/vehicles.md "The medics"): they run from the ambulance or the
## helicopter to whoever is ill, lay them on it and wheel them back, and at the hospital in by the
## door. They leave the machine and enter it through its open rear doors, over its floor. When the machine leaves without them they still lay the patient down, and wait there.
extends Node3D

const DriveGround := preload("res://scripts/tools/drive_ground.gd")
const DriveObstacles := preload("res://scripts/tools/drive_obstacles.gd")
const FootWay := preload("res://scripts/tools/foot_way.gd")
const LoadingBay := preload("res://scripts/tools/loading_bay.gd")
const WalkerBody := preload("res://scripts/tools/walker_body.gd")
const WalkerFigure := preload("res://scripts/tools/walker_figure.gd")
const Stretcher := preload("res://assets/models/stretcher/stretcher.glb")

enum Step { AWAY, SEARCHING, OPENING, OUT, LIFTING, WAITING, SEARCHING_BACK, BACK, SHUTTING, ABOARD, SEARCHING_IN, IN, LEFT }

## How whoever is ill leaves: on the stretcher, on their own feet between the medics, or not at all.
enum Care { STRETCHER, WALKS, WELL }

const SEARCH_US := 4000
const RUN_MPS := 4.2
const WHEEL_MPS := 2.6
const LIFT_S := 4.4
# How long until a patient on foot stands between the medics, and until one is found well.
const JOIN_S := 2.6
const LOOK_OVER_S := 6.0
# A patient on foot, and medics with nobody to bring.
const AMBLE_MPS := 1.15
const RETURN_MPS := 1.9
# How far round the first medic a patient on foot walks, and how far that medic bends to look.
const ROUND_M := 1.7
const LOOK_BOW := 0.28
# The shares of the lift by which the patient stands at the stretcher's side, and lies on it.
const STEP_UP := 0.26
const LYING := 0.82
# The medics' places before and behind the middle of the stretcher, and where it stops short of the patient.
const REACH_M := 1.42
const SHORT_M := 2.2
# Where the clip that lies them down begins, in the stretcher's frame: its right side and its head's end.
const BESIDE := Vector2(0.60, 0.0)
const TURN_RATE := 5.0
const AXLE_M := 0.7
const FIGURES: Array[String] = ["medic_man", "medic_woman"]
# In and out of the machine.
const LOADING_MPS := 1.5
# The bed's frame over its wheels, how far the folded legs keep of that, and how much lower than the
# machine's floor the raised bed's wheels would hang.
const FRAME_M := 0.67
const FOLDED := 0.4
const RAISED_M := 0.38
# How fast a back bends, radians a second.
const BOW_RATE := 2.2
# How far the medics bend to a lowered stretcher.
const LOW_BOW := 0.5
# How far in from the rear edge someone without the stretcher is seen, and how a patient on foot bends.
const DOORWAY_M := 0.3
const ACHE_BOW := 0.35

var step := Step.AWAY
var care := Care.STRETCHER
## No way was found from the patient to the machine where it stands.
var no_way := false
## Whether that is because something stands right behind the machine.
var no_room := false
## A DriveTaxi.Person.
var patient: RefCounted
## How far the machine's rear doors are open, by its owner.
var doors_open := 0.0
## The bay of the machine they come from and go to. Set before fetch() and bring_by().
var bay: LoadingBay

var _simulation: Node
var _obstacles: DriveObstacles
var _medics: Array[WalkerFigure] = []
var _phases: Array[float] = [0.26, 0.26]
var _facing: Array[float] = [0.0, 0.0]
var _stretcher: Node3D
var _blanket: Node3D
var _legs: Node3D
# The end of the blanket at the feet, z in the stretcher's frame.
var _blanket_feet := 0.0
var _bows: Array[float] = [0.0, 0.0]

var _doors := PackedVector3Array()
var _keep_off: Array[FootWay.KeepOff] = []
var _detour := 15.0
# Whether the way out of the machine is still to be looked at.
var _is_new_place := false
var _way: FootWay
# What follows once the doors are open.
var _then := Step.OUT
var _onward := PackedVector3Array()
# Whether the machine stands where the way out began.
var _same_place := false

var _line := PackedVector3Array()
var _along := PackedFloat32Array()
var _far := 0.0
var _at := Vector3.ZERO
# The way the stretcher's feet end points; it travels head first when `_turned`.
var _yaw := 0.0
var _turned := false
var _pace := 0.0
var _lifted := 0.0
var _stood := Transform3D.IDENTITY
# A patient on foot: which way they face, and their stride.
var _patient_yaw := 0.0
var _patient_phase := 0.0


func _init(simulation: Node, obstacles: DriveObstacles) -> void:
	_simulation = simulation
	_obstacles = obstacles
	visible = false


func _ready() -> void:
	_stretcher = Stretcher.instantiate()
	add_child(_stretcher)
	_blanket = _stretcher.find_child("blanket*", true, false)
	_legs = _stretcher.find_child("legs*", true, false)
	if _blanket is MeshInstance3D:
		_blanket_feet = (_blanket as MeshInstance3D).get_aabb().position.z
	for figure in FIGURES:
		_medics.append(WalkerFigure.new(figure))
		add_child(_medics[-1])


## The machine stands at its `bay`: the crew fetches `who`. `no_way` is
## set where they cannot get there on foot.
func fetch(who: RefCounted, keep_off: Array[FootWay.KeepOff],
		detour: float, known: FootWay = null) -> void:
	patient = who
	if who != null:
		care = _care_of(who)
	_doors = bay.doors()
	_keep_off = keep_off
	_detour = detour
	no_way = false
	no_room = false
	_is_new_place = true
	if step == Step.AWAY:
		_begin_search(patient.at, known)
		step = Step.SEARCHING


## Whether the machine's rear doors are to be open for them.
func wants_doors() -> bool:
	return bay != null and (step in [Step.OPENING, Step.OUT, Step.LIFTING, Step.WAITING, Step.SEARCHING_BACK, Step.BACK]
		or step in [Step.IN, Step.LEFT] and _far < bay.lip_z - bay.middle.z + 4.5)


## Whether one of them or the stretcher is in the doorway.
func in_doorway() -> bool:
	return bay != null and (step in [Step.OPENING, Step.SHUTTING]
		or step in [Step.OUT, Step.LIFTING, Step.BACK, Step.IN, Step.LEFT] and bay.is_in_doorway(_at))


## The machine left without them.
func leave() -> void:
	_doors = PackedVector3Array()
	_same_place = false
	bay = null
	match step:
		Step.SEARCHING:
			_way = null
			step = Step.AWAY
		Step.SEARCHING_BACK, Step.BACK:
			_way = null
			_pace = 0.0
			step = Step.WAITING
			_show_all(true)


## Brings `who` out of the machine, by the way that `search` is looking for from beside it and by
## `onward` from its end, and in by the door there. Without `search` they stay beside the machine.
func bring_by(who: RefCounted, search: FootWay, onward := PackedVector3Array()) -> void:
	patient = who
	care = _care_of(who)
	_lifted = 1.0
	_onward = onward
	_way = search
	if search == null:
		var line := bay.way_out(bay.open_doors(_obstacles)[0])
		line.append(line[-1] + (line[-1] - line[-2]).normalized() * 3.0)
		_set_out(line, Step.LEFT)
	else:
		step = Step.SEARCHING_IN


static func _care_of(who: RefCounted) -> Care:
	var set_to: Variant = who.get("care")
	return Care.STRETCHER if set_to == null else set_to


## Whether whoever they looked at can stay at home.
func has_found_well() -> bool:
	return care == Care.WELL and patient != null and step == Step.WAITING


## Lets go of the patient, who is well, where they stand.
func release() -> void:
	patient.at = _stood.origin
	patient.facing = _patient_yaw
	patient = null


## Whether the crew has the patient, who is drawn here from then on.
func holds(who: RefCounted) -> bool:
	return who != null and who == patient and (step >= Step.LIFTING or _lifted >= 1.0)


## Whether they have gone in.
func is_done() -> bool:
	return step == Step.IN and _far > _along[-1] + REACH_M


func position_now() -> Vector3:
	return _at


## Where the medics are that can be seen.
func people() -> PackedVector3Array:
	var found := PackedVector3Array()
	if visible:
		for medic in _medics:
			if medic.visible:
				found.append(medic.global_position)
	return found


func _begin_search(from: Vector3, known: FootWay = null) -> void:
	_way = FootWay.new(_simulation, _obstacles, from, _doors, _keep_off, _detour)
	_way.know(known)


# One step of the search: whether it is done.
func _search() -> bool:
	var reach := 0.0
	for goal in _way._goals:
		reach = maxf(reach, _way._start.distance_to(goal))
	var middle := _way._start.lerp(_way._goals[0], 0.5)
	if not _obstacles.read_round(Vector2(middle.x, middle.z), reach * 0.5 + 12.0):
		return false
	if _is_new_place:
		_is_new_place = false
		var open := bay.open_doors(_obstacles)
		no_room = open.is_empty()
		if no_room:
			return true
		if open.size() < _doors.size():
			_doors = open
			var known := _way
			_begin_search(known._start, known)
	return _way.search(SEARCH_US)


func advance(delta: float) -> void:
	match step:
		Step.SEARCHING:
			if not _search():
				return
			var line := _found()
			if line.is_empty():
				step = Step.AWAY
				no_way = true
				return
			line.reverse()
			_same_place = true
			_set_out(line, Step.OUT)
		Step.OPENING:
			if doors_open >= 0.95:
				step = _then
		Step.OUT:
			_travel(delta, _pace_here(RUN_MPS), _along[-1] - SHORT_M)
			if _far >= _along[-1] - SHORT_M - 0.01:
				_begin_lift()
		Step.LIFTING:
			_pace = 0.0
			_lifted = minf(_lifted + delta / [LIFT_S, JOIN_S, LOOK_OVER_S][care], 1.0)
			if _lifted >= 1.0:
				step = Step.WAITING
		Step.WAITING:
			_pace = 0.0
			if has_found_well():
				_draw(delta)
				return
			_carry()
			if _same_place:
				_line.reverse()
				_go_back(_line, _along[-1] - _far)
			elif not _doors.is_empty() and not no_way:
				_begin_search(_at)
				step = Step.SEARCHING_BACK
		Step.SEARCHING_BACK:
			if _search():
				var line := _found()
				if line.is_empty():
					step = Step.WAITING
					no_way = true
				else:
					_go_back(line, 0.0)
		Step.BACK:
			# On foot the last is in the doorway while the first has room before the bulkhead.
			var end := _along[-1]
			if care != Care.STRETCHER:
				end -= maxf(bay.lip_z - DOORWAY_M - 0.1 - bay.middle.z - REACH_M, 0.0)
			_travel(delta, _pace_here(_going_mps()), end)
			_carry()
			if _far >= end - 0.01:
				step = Step.SHUTTING
		Step.SHUTTING:
			_pace = 0.0
			if doors_open <= 0.02:
				_go_aboard()
		Step.SEARCHING_IN:
			if _search():
				var line := _from_bay(_way.points)
				var stay := _way.points.is_empty() and _onward.is_empty()
				_way = null
				_set_out(line, Step.LEFT if stay else Step.IN)
		Step.IN:
			_travel(delta, _pace_here(_going_mps()), INF)
		Step.LEFT:
			_travel(delta, _pace_here(_going_mps()), _along[-1] - REACH_M)
	if step > Step.SEARCHING and step not in [Step.ABOARD, Step.SEARCHING_IN]:
		_draw(delta)


func _going_mps() -> float:
	return [WHEEL_MPS, AMBLE_MPS, RETURN_MPS][care]


func _carry() -> void:
	if patient != null:
		patient.at = _at


# The way found, on into the machine; empty where there is none.
func _found() -> PackedVector3Array:
	var line := _way.points
	_way = null
	if not line.is_empty():
		var inward := bay.way_out(line[-1])
		inward.reverse()
		line.append_array(inward.slice(1))
	return line


# From the bay by the way found, or else round the machine, and onward.
func _from_bay(found: PackedVector3Array) -> PackedVector3Array:
	var line := bay.way_out(_way._start)
	if found.size() > 1:
		line.append_array(found.slice(1))
	elif not _onward.is_empty():
		var corners := bay.round_it(_onward[0])
		corners.reverse()
		line.append_array(corners)
		line.append(_onward[0])
	else:
		line.append(line[-1] + (line[-1] - line[-2]).normalized() * 3.0)
	line.append_array(_onward.slice(1))
	return line


func _set_out(line: PackedVector3Array, how: Step) -> void:
	_go(line, how)
	_then = how
	step = Step.OPENING


func _go_aboard() -> void:
	step = Step.ABOARD
	_show_all(false)
	if patient != null:
		patient.figure.visible = false


# Slower through the doorway.
func _pace_here(pace: float) -> float:
	if bay == null:
		return pace
	return lerpf(LOADING_MPS, pace, smoothstep(bay.lip_z + 0.6, bay.lip_z + 2.4, _behind(_at)))


func _behind(at: Vector3) -> float:
	return INF if bay == null else bay.behind(at)


func _go(line: PackedVector3Array, how: Step) -> void:
	_bows.fill(bay.bow_inside)
	_measure(line)
	_far = 0.0
	_turned = false
	step = how
	visible = true
	_at = _on_line(0.0)
	_yaw = _yaw_of(_ahead())
	_facing = [_yaw, _yaw]
	_patient_yaw = _yaw + PI
	if care != Care.STRETCHER:
		# The first is in the doorway already: the stretcher stands behind them.
		_far = maxf(bay.lip_z - DOORWAY_M - bay.middle.z - REACH_M, 0.0)
		_at = _on_line(_far)


func _go_back(line: PackedVector3Array, from: float) -> void:
	_measure(line)
	_far = from
	# Whichever end is nearer the way leads.
	_turned = absf(angle_difference(_yaw, _yaw_of(_ahead()))) > PI * 0.5
	step = Step.BACK


func _measure(line: PackedVector3Array) -> void:
	_line = line
	_along = PackedFloat32Array([0.0])
	for i in range(1, line.size()):
		_along.append(_along[-1] + maxf(Vector2(line[i].x - line[i - 1].x, line[i].z - line[i - 1].z).length(), 0.001))


# The point so far along, straight on past either end.
func _on_line(far: float) -> Vector3:
	var i := 1
	while i < _along.size() - 1 and _along[i] < far:
		i += 1
	var share := (far - _along[i - 1]) / (_along[i] - _along[i - 1])
	return _line[i - 1] + (_line[i] - _line[i - 1]) * share


func _ahead() -> Vector3:
	return _on_line(_far + 1.0) - _on_line(maxf(_far - 0.6, 0.0))


static func _yaw_of(way: Vector3) -> float:
	return atan2(-way.x, -way.z)


func _travel(delta: float, pace: float, until: float) -> void:
	var was := _far
	_pace = lerpf(_pace, pace, 1.0 - exp(-4.0 * delta))
	_far = maxf(minf(_far + _pace * delta, until), was)
	if delta > 0.0:
		_pace = (_far - was) / delta
	var next := _on_line(_far)
	next.y = _floor(next, _at.y if was > 0.0 else next.y)
	_at = next
	var wanted := _yaw_of(_ahead()) + (PI if _turned else 0.0)
	_yaw = lerp_angle(_yaw, wanted, 1.0 - exp(-TURN_RATE * delta))


func _floor(at: Vector3, near_y: float) -> float:
	if bay != null and _behind(at) < bay.lip_z + 0.4:
		var place := bay.at.affine_inverse() * at
		return (bay.at * Vector3(place.x, 0.0, place.z)).y
	return maxf(DriveGround.height(_simulation, Vector2(at.x, at.z), near_y),
		_obstacles.roof_below(Vector3(at.x, near_y + DriveGround.STEP_UP_M, at.z)))


func _begin_lift() -> void:
	step = Step.LIFTING
	_lifted = 0.0
	_stood = Transform3D(Basis(Vector3.UP, patient.facing), patient.at)
	_patient_yaw = patient.facing


# --- Drawing ---------------------------------------------------------------------------------

func _show_all(on: bool) -> void:
	_stretcher.visible = on and care == Care.STRETCHER
	for medic in _medics:
		medic.visible = on


func _draw(delta: float) -> void:
	var on_foot := care != Care.STRETCHER
	var feet := Vector3(-sin(_yaw), 0.0, -cos(_yaw))
	# On the slope between its axles.
	var fore := _at + feet * AXLE_M
	var aft := _at - feet * AXLE_M
	fore.y = _floor(fore, _at.y)
	aft.y = _floor(aft, _at.y)
	var slope := fore - aft
	slope.y = clampf(slope.y, -0.8, 0.8)
	var bed := Transform3D(Basis.looking_at(slope.normalized()), Vector3(_at.x, (fore.y + aft.y) * 0.5, _at.z))
	# At the machine the legs fold up while the medics hold the bed, which slides in over the floor.
	var behind := _behind(_at)
	var fold := 0.0 if bay == null else 1.0 - smoothstep(bay.lip_z + 1.05, bay.lip_z + 1.9, behind)
	if fold > 0.0:
		bed.origin.y += (bay.deck_m - RAISED_M) * fold
	# Lowered for the patient, while they step up and lie down.
	var low := smoothstep(0.0, STEP_UP * 0.9, _lifted) * (1.0 - smoothstep(LYING, 1.0, _lifted)) if step == Step.LIFTING and not on_foot else 0.0
	bed.origin.y -= RAISED_M * low
	if _legs != null:
		var left := lerpf(1.0, FOLDED, maxf(fold, low))
		_legs.scale.y = left
		_legs.position.y = FRAME_M * (1.0 - left)
	_stretcher.transform = bed
	_stretcher.visible = not on_foot
	if _blanket != null:
		# Drawn up from the feet.
		var drawn := smoothstep(LYING, 0.97, _lifted)
		_blanket.visible = drawn > 0.02
		_blanket.scale.z = maxf(drawn, 0.02)
		_blanket.position.z = _blanket_feet * (1.0 - _blanket.scale.z)
	var going := step in [Step.OUT, Step.BACK, Step.IN, Step.LEFT] and _pace > 0.05
	var reach_m := REACH_M if bay == null or on_foot else lerpf(bay.reach_m, REACH_M, smoothstep(bay.middle.z, bay.lip_z - 0.3, behind))
	for i in 2:
		# The first at the feet end.
		var end := 1.0 if i == 0 else -1.0
		var leads := (i == 0) != _turned
		var at := _at + feet * end * reach_m
		at.y = _floor(at, _at.y)
		var inside := _behind(at)
		if bay != null:
			at.y += bay.step_up(inside)
		var to_bed := _yaw + (PI if i == 0 else 0.0)
		var bend := LOW_BOW * low
		if on_foot and step in [Step.LIFTING, Step.WAITING]:
			var to: Vector3 = (patient.figure.position if patient != null else _stood.origin) - at
			to_bed = atan2(-to.x, -to.z)
			if care == Care.WELL and i == 0 and step == Step.LIFTING:
				bend = LOOK_BOW * smoothstep(0.1, 0.25, _lifted) * (1.0 - smoothstep(0.75, 0.9, _lifted))
		_bows[i] = move_toward(_bows[i], maxf(bend, 0.0 if bay == null else bay.bow(inside)), BOW_RATE * delta)
		# Against the bulkhead he turns round to the patient.
		var wanted := _yaw + (PI if _turned else 0.0) if going and (on_foot or inside > (0.9 if bay == null else bay.middle.z)) else to_bed
		_facing[i] = lerp_angle(_facing[i], wanted, 1.0 - exp(-8.0 * delta))
		var running := smoothstep(WalkerBody.RUN_FROM_MPS, WalkerBody.RUN_FULL_MPS, _pace)
		var walking := minf(_pace / WalkerBody.WALK_MPS, 1.0)
		_phases[i] = fposmod(_phases[i] + _pace * delta / _medics[i].stride_m(maxf(walking, WalkerBody.SLOW_REACH), running), 1.0)
		# The figures face +Z.
		_medics[i].transform = Transform3D(Basis(Vector3.UP, _facing[i] + PI), at)
		_medics[i].pose(delta, _phases[i], walking, running, 0.0, 0.0,
			0 if on_foot else -1 if leads and going else 1, _bows[i])
		_medics[i].visible = _is_out(REACH_M if leads else -REACH_M) and not (on_foot and _is_inside(inside))
	if patient == null or not (step >= Step.LIFTING or _lifted >= 1.0):
		return
	if on_foot:
		_draw_on_foot(delta)
	else:
		_draw_patient(bed)


# Farther in than the doorway, where the stretcher stands.
func _is_inside(behind: float) -> bool:
	return bay != null and behind < bay.lip_z - DOORWAY_M - 0.05


# Round the first medic to between the two, and along with them; or looked at where they stand.
func _draw_on_foot(delta: float) -> void:
	var figure: WalkerFigure = patient.figure
	var at := _at
	var pace := _pace
	var wanted := _yaw + (0.0 if _turned else PI)
	var ache := 1.0
	if care == Care.WELL:
		at = _stood.origin
		pace = 0.0
		wanted = atan2(_at.x - at.x, _at.z - at.z)
		ache = 1.0 - smoothstep(0.55, 0.85, _lifted)
	elif step == Step.LIFTING:
		var aside := (_at - _stood.origin).cross(Vector3.UP).normalized() * ROUND_M
		# On the side where that medic does not stand.
		if aside.dot(_medics[0].position - _stood.origin) > 0.0:
			aside = -aside
		var bend := (_stood.origin + _at) * 0.5 + aside
		var share := smoothstep(0.0, 1.0, _lifted)
		var on := _stood.origin.lerp(bend, share).lerp(bend.lerp(_at, share), share)
		pace = 0.0 if delta <= 0.0 else Vector2(on.x - figure.position.x, on.z - figure.position.z).length() / delta
		if _lifted <= delta / JOIN_S:
			pace = 0.0
		at = on
		var ahead := (bend - _stood.origin).lerp(_at - bend, share)
		wanted = atan2(ahead.x, ahead.z)
	elif step == Step.WAITING:
		wanted = _patient_yaw
	at.y = _floor(at, _at.y)
	var inside := _behind(at)
	var bow := ACHE_BOW * ache
	if bay != null:
		at.y += bay.step_up(inside)
		bow = maxf(bow, bay.bow(inside))
	_patient_yaw = lerp_angle(_patient_yaw, wanted, 1.0 - exp(-7.0 * delta))
	var walking := minf(pace / WalkerBody.WALK_MPS, 1.0)
	_patient_phase = fposmod(_patient_phase + pace * delta / figure.stride_m(maxf(walking, WalkerBody.SLOW_REACH), 0.0), 1.0)
	figure.transform = Transform3D(Basis(Vector3.UP, _patient_yaw), at)
	figure.pose(delta, _patient_phase, walking, 0.0, 0.0, 0.0, 0, bow, ache)
	figure.visible = _is_out(0.0) and not _is_inside(inside)


# Whether what is `ahead` of the stretcher's middle has not gone in by the door yet.
func _is_out(ahead: float) -> bool:
	return step != Step.IN or _far + ahead <= _along[-1]


# First on foot to the lowered stretcher's side, then down onto it, and up with it.
func _draw_patient(bed: Transform3D) -> void:
	var figure: WalkerFigure = patient.figure
	figure.visible = _is_out(0.0)
	var side := 1.0 if bed.basis.x.dot(_stood.origin - bed.origin) >= 0.0 else -1.0
	if _lifted < STEP_UP:
		var beside := bed * Vector3(side * BESIDE.x, 0.0, BESIDE.y)
		beside.y = _floor(beside, bed.origin.y)
		var way := beside - _stood.origin
		var share := smoothstep(0.0, 1.0, _lifted / STEP_UP)
		# Their back to the stretcher at the end.
		var ahead := atan2(way.x, way.z)
		var off := atan2(bed.basis.x.x * side, bed.basis.x.z * side)
		var facing := lerp_angle(lerp_angle(_stood.basis.get_euler().y, ahead, smoothstep(0.0, 0.25, share)), off, smoothstep(0.65, 1.0, share))
		figure.transform = Transform3D(Basis(Vector3.UP, facing), _stood.origin + way * share)
		var pace := sin(PI * share)
		figure.pose(0.0, fposmod(way.length() * share / figure.stride_m(0.6, 0.0), 1.0), 0.6 * pace, 0.0, 0.0, 0.0, 0, 0.4, 1.0)
		return
	figure.transform = bed * Transform3D(Basis(Vector3.UP, PI), Vector3(0.0, RAISED_M, 0.0))
	figure.act("lie" if side > 0.0 else "lie_left", clampf((_lifted - STEP_UP) / (LYING - STEP_UP), 0.0, 1.0))
