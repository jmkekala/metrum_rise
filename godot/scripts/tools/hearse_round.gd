# SPDX-License-Identifier: GPL-3.0-or-later

## Fetching the dead (docs/vehicles.md "The hearse"): who waits at a home, the two bearers who carry the
## coffin out to the hearse and in at the cemetery, and how calmly it was driven between. drive_taxi.gd
## owns it, leads the way and pays; drive_mode.gd draws the hearse.
##
## Rust methods called: set_player_drives_hearse(), get_waiting_dead(), take_dead(), return_dead(), bury_dead()
extends Node3D

const BearerCrew := preload("res://scripts/tools/bearer_crew.gd")
const DriveObstacles := preload("res://scripts/tools/drive_obstacles.gd")
const Facts := preload("res://scripts/tools/hearse_facts.gd")
const FootWay := preload("res://scripts/tools/foot_way.gd")
const LoadingBay := preload("res://scripts/tools/loading_bay.gd")

## One plain line for the player.
signal told(line: String)
## The coffin was carried off at the cemetery after a calm drive, or a rough one.
signal delivered(calm: bool)

enum Step { FREE, TO_HOME, LOADING, TO_CEMETERY, UNLOADING, SPILT, RELOADING }

const GATE_S := 1.0
# A crash throws the tailgate open and the coffin out from so hard on, m/s, and the coffin so fast.
const SPILL_MPS := 9.0
const FLUNG_GATE_S := 0.18
const SLIDE_SHARE := 0.5
const SLIDE_MPS := Vector2(5.0, 8.0)
const SPIN_MOST := 0.7
## The bearers walk so far back for it, and set off once the hearse has stood so long.
const FETCH_BACK_M := 45.0
const STOOD_S := 1.0
const STOOD_MPS := 0.3
const DETOUR_M := 25.0
# It may roll so far before its bearers no longer find it.
const ROLLED_M := 0.5
# After a delivery it is driven on by the next pair.
const FORGET_M := 90.0
# What a passenger lying down would mind: turning and braking harder than this, m/s2, faster than this, a
# knock harder than this, and how much of each second or m/s of it a calm drive bears.
const HARD_MPS2 := 7.5
const HARD_MOST_MPS2 := 12.0
const HARD_SHARE := 0.13
const FAST_MPS := 28.0
const FAST_SHARE := 0.012
const KNOCK_MPS := 2.0
const KNOCK_SHARE := 0.12
const ROUGH_GROUND_SHARE := 0.10
const ROUGH_GROUND_MPS := 12.0

var simulation_node: Node
var obstacles: DriveObstacles
var step := Step.FREE
## Where the job leads now, and the job as the phone offered it.
var job := {}
## How far the tailgate is open.
var gate := 0.0
## Whether the player has the hearse: the city's own leave a body to them.
var drives := false:
	set(value):
		drives = value
		if drives != _told_drives:
			set_process(true)

var _told_drives := false
# What the simulation is still to hear of the body the player had.
var _owed := &"":
	set(value):
		_owed = value
		if _owed != &"":
			set_process(true)
var _crew: BearerCrew
var _gone: Array[BearerCrew] = []
var _frame := Transform3D.IDENTITY
var _stood := Vector3.INF
var _speed := 0.0
# 1 and over is no calm drive.
var _rough := 0.0
var _is_away := false
var _stood_s := 0.0


func _init(simulation: Node) -> void:
	set_process(false)
	simulation_node = simulation


## Another city is loaded: nothing of this one's is left to tell.
func forget_city() -> void:
	_owed = &""
	_told_drives = false
	_end()


## The player drives something else, or nothing: the body waits again.
func rest() -> void:
	if step != Step.FREE:
		_owed = &"return_dead"
	drives = false
	_end()


func _end() -> void:
	step = Step.FREE
	job = {}
	gate = 0.0
	_is_away = false
	for crew in _gone + ([_crew] if _crew != null else []):
		crew.queue_free()
	_gone.clear()
	_crew = null


## The job is given up here; whether there was one.
func give_up() -> bool:
	if step == Step.FREE:
		return false
	step = Step.FREE
	job = {}
	_owed = &"return_dead"
	if _crew != null:
		_crew.sit(false)
	return true


func _process(_delta: float) -> void:
	# In this order: what became of the last body, then whether there may be another.
	if _owed != &"" and simulation_node.call(_owed):
		_owed = &""
	if _owed == &"" and drives != _told_drives and simulation_node.set_player_drives_hearse(drives):
		_told_drives = drives
	if _owed == &"" and drives == _told_drives:
		set_process(false)


## The dead who wait near `from`, at most so many: `{has_cemetery, dead}`, or `false` when it cannot be
## asked now.
func waiting(from: Vector3, most: int) -> Variant:
	return simulation_node.get_waiting_dead(from, most) if _told_drives and _owed == &"" else false


## Takes the job of `offer`; whether the simulation has answered.
func take(offer: Dictionary) -> bool:
	if _owed != &"" or not _told_drives:
		return false
	var got: int = simulation_node.take_dead(offer["dead"]["home_key"], offer["dead"]["cemetery_key"])
	if got == 0:
		told.emit("The city's hearse is on its way there already")
	if got != 1:
		return got == 0
	set_out(offer)
	return true


## The body of `offer` is the player's: off to the home.
func set_out(offer: Dictionary) -> void:
	job = offer
	_rough = 0.0
	step = Step.TO_HOME


## Where to stop next.
func goal() -> Vector3:
	if step == Step.SPILT:
		return _crew.loose_at()
	return _place()["stop"]


func _place() -> Dictionary:
	return job["dead"]["home" if step <= Step.LOADING else "cemetery"]


## The hearse stands where the way led.
func arrive() -> void:
	if _crew == null or _is_away or step == Step.SPILT and not _crew.has_come_to_rest():
		return
	_stood = _frame.origin
	_crew.bay = LoadingBay.hearse(_frame)
	var round_it := FootWay.KeepOff.new()
	round_it.at = Vector2(_frame.origin.x, _frame.origin.z)
	round_it.yaw = _frame.basis.get_euler().y
	round_it.rect = Facts.GROUND
	if step == Step.TO_HOME:
		_crew.fetch_from(_place()["way"], [round_it], DETOUR_M)
		step = Step.LOADING
	elif step == Step.SPILT:
		_crew.fetch_loose([round_it], DETOUR_M)
		step = Step.RELOADING
	else:
		_crew.carry_in(_place()["way"], [round_it], DETOUR_M)
		step = Step.UNLOADING


## Whether the hearse waits for its bearers.
func holds_still() -> bool:
	return _crew != null and _crew.holds_hearse()


## Whether nobody sits at its wheel.
func driver_is_out() -> bool:
	return _is_away or (_crew != null and _crew.driver_is_out())


## How far the front doors are open, the driver's first.
func doors() -> Vector2:
	return Vector2.ZERO if _crew == null else _crew.doors()


## Whether the drive so far earns its pay.
func is_calm() -> bool:
	return _rough < 1.0


func _shake(by: float) -> void:
	if step != Step.TO_CEMETERY:
		return
	var was_calm := is_calm()
	_rough += by
	if was_calm and not is_calm():
		told.emit("Too rough a drive to be paid for")


## The hearse was knocked at `mps`.
func knocked(mps: float) -> void:
	if step == Step.TO_CEMETERY and mps >= SPILL_MPS and _crew != null and _crew.has_coffin_aboard():
		_rough = maxf(_rough, 1.0)
		_crew.throw_coffin(_frame, clampf(mps * SLIDE_SHARE, SLIDE_MPS.x, SLIDE_MPS.y), _spin_of(_frame.origin))
		_stood_s = 0.0
		step = Step.SPILT
		told.emit("The coffin slid out")
		return
	_shake(maxf(mps - KNOCK_MPS, 0.0) * KNOCK_SHARE)


# To one side or the other by where it happened.
static func _spin_of(at: Vector3) -> float:
	return SPIN_MOST * sin(at.x * 0.7 + at.z * 1.3)


## How far the hearse is from the coffin in the street, or INF.
func spilt_m() -> float:
	return _frame.origin.distance_to(_crew.loose_at()) if step == Step.SPILT else INF


## Whether the bearers can set off for it from here.
func can_fetch_back() -> bool:
	return step == Step.SPILT and _stood_s >= STOOD_S and _crew.has_come_to_rest() and spilt_m() < FETCH_BACK_M \
		and not has_tried_here()


## How far behind the hearse the traffic has to keep clear for the coffin and those who fetch it.
func room_behind_m() -> float:
	if _crew == null:
		return 0.0
	var loose := _crew.loose_at()
	return clampf((_frame.affine_inverse() * loose).z, 0.0, FETCH_BACK_M) if loose.is_finite() else 0.0


## It goes off the road for `delta` s.
func shaken(delta: float) -> void:
	_shake(ROUGH_GROUND_SHARE * minf(_speed / ROUGH_GROUND_MPS, 1.0) * delta)


## It speeds up or slows down and turns so hard for `delta` s, m/s2.
func swayed(delta: float, ahead: float, sideways: float) -> void:
	var hard := clampf(Vector2(ahead, sideways).length() - HARD_MPS2, 0.0, HARD_MOST_MPS2)
	_shake((hard * HARD_SHARE + maxf(_speed - FAST_MPS, 0.0) * FAST_SHARE) * delta)


## One frame with the hearse at `frame`.
func advance(delta: float, frame: Transform3D, speed: float) -> void:
	_frame = frame
	_speed = absf(speed)
	if _crew == null:
		_crew = BearerCrew.new(simulation_node, obstacles)
		add_child(_crew)
	if _is_away and frame.origin.distance_to(_stood) > ROLLED_M:
		_is_away = false
	_stood_s = _stood_s + delta if _speed < STOOD_MPS else 0.0
	var open := move_toward(gate, 1.0 if _crew.wants_gate() else 0.0, delta / (FLUNG_GATE_S if step == Step.SPILT else GATE_S))
	gate = open
	_crew.gate_open = open
	_crew.advance(delta)
	match step:
		Step.LOADING:
			if _crew.no_way:
				_say_no_way()
				step = Step.TO_HOME
			elif _crew.stage == BearerCrew.Stage.SEEKING and frame.origin.distance_to(_stood) > ROLLED_M:
				_crew.sit(false)
				step = Step.TO_HOME
			elif _crew.has_coffin_aboard():
				step = Step.TO_CEMETERY
		Step.RELOADING:
			if _crew.no_way:
				_say_no_way()
				step = Step.SPILT
			elif _crew.has_coffin_aboard():
				step = Step.TO_CEMETERY
				told.emit("Too rough a drive to be paid for")
		Step.UNLOADING:
			if _crew.no_way:
				_say_no_way()
				step = Step.TO_CEMETERY
			elif _crew.stage == BearerCrew.Stage.SEEKING_IN and frame.origin.distance_to(_stood) > ROLLED_M:
				_crew.sit(true)
				step = Step.TO_CEMETERY
			elif _crew.stage == BearerCrew.Stage.CARRYING_IN and not _crew.holds_hearse():
				_owed = &"bury_dead"
				step = Step.FREE
				job = {}
				_gone.append(_crew)
				_crew = null
				_is_away = true
				delivered.emit(is_calm())
	for crew: BearerCrew in _gone.duplicate():
		crew.advance(delta)
		if crew.is_gone() or crew.position_now().distance_to(frame.origin) > FORGET_M:
			crew.queue_free()
			_gone.erase(crew)


func _say_no_way() -> void:
	told.emit("No room behind the hearse for the coffin" if _crew.no_room else "No way through to the hearse")


## Whether whoever stands here has tried and found no way, until the hearse has moved.
func has_tried_here() -> bool:
	return _crew != null and _crew.no_way and _frame.origin.distance_to(_stood) < ROLLED_M


## The bearers in their seats and the coffin go with the body of the hearse as it is drawn at `body`.
func ride(body: Transform3D) -> void:
	if _crew != null:
		_crew.visible = not _is_away
		_crew.ride(body)
