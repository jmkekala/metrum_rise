# SPDX-License-Identifier: GPL-3.0-or-later

## The hearse's job (docs/vehicles.md "The hearse"): whom the phone offers, what the simulation is told,
## the bearers' way with the coffin, and the pay for a calm drive.
extends SceneTree

const BearerCrew := preload("res://scripts/tools/bearer_crew.gd")
const DriveObstacles := preload("res://scripts/tools/drive_obstacles.gd")
const DriveTaxi := preload("res://scripts/tools/drive_taxi.gd")
const Facts := preload("res://scripts/tools/hearse_facts.gd")

const STEP_S := 0.05

var failures := 0


class City extends Node:
	var busy := false
	var drives := false
	var dead: Array[int] = []
	var taken := 0
	var buried := 0
	var returned := 0
	var has_cemetery := true
	func get_taxi_route(from: Vector3, to: Vector3) -> Variant:
		return {"length_m": from.distance_to(to), "points": PackedVector3Array([from, Vector3(to.x, 0, 2)]), "to_kerb_m": 3.0}
	func get_walked_surface(at: Vector2, from_y: float) -> Vector2: return Vector2(get_surface_below(at, from_y), 0.0)
	func get_surface_below(_at: Vector2, _from_y: float) -> float:
		return 0.0
	func get_world_surface_height(_at: Vector2) -> float:
		return 0.0
	func get_camera_water_surface_at(_at: Vector2) -> float:
		return NAN
	func get_terrain_world_size() -> Vector2:
		return Vector2(4000.0, 4000.0)
	func get_taxi_fares(_near: Vector3, _radius: float, _trip: float, _most: int) -> Variant:
		return []
	func place(id: int, zone: String, x: float) -> Dictionary:
		return {"id": id, "zone": zone, "place": "", "stop": Vector3(x, 0, 2),
			"way": PackedVector3Array([Vector3(x + 10, 0, 6), Vector3(x + 10, 0, 14)])}
	func set_player_drives_hearse(on: bool) -> bool:
		if busy:
			return false
		drives = on
		if not on and taken > 0:
			taken = 0
			returned += 1
		return true
	func get_waiting_dead(_near: Vector3, _most: int) -> Variant:
		if busy:
			return false
		var list: Array[Dictionary] = []
		for key in dead:
			list.append({"home": place(key, "residential", 300.0), "cemetery": place(99, "cemetery", 900.0),
				"home_key": key, "cemetery_key": 99})
		return {"has_cemetery": has_cemetery, "dead": list}
	func take_dead(home: int, cemetery: int) -> int:
		if busy:
			return -1
		if home not in dead or cemetery != 99:
			return 0
		dead.erase(home)
		taken = home
		return 1
	func return_dead() -> bool:
		if busy:
			return false
		if taken > 0:
			dead.append(taken)
			returned += 1
		taken = 0
		return true
	func bury_dead() -> bool:
		if busy:
			return false
		buried += int(taken > 0)
		taken = 0
		return true


func expect(value: bool, message: String) -> void:
	if not value:
		failures += 1
		push_error(message)


func _init() -> void:
	_run.call_deferred()


func _drive(taxi: DriveTaxi, x: float, speed: float, seconds := STEP_S) -> void:
	# The nose along +x, where the way leads.
	var frame := Transform3D(Basis(Vector3.UP, -PI * 0.5), Vector3(x, 0, 2))
	for i in maxi(roundi(seconds / STEP_S), 1):
		taxi.van = frame
		taxi.advance(STEP_S, frame.origin, speed)
		taxi.hearse._process(STEP_S)
		taxi.hearse.ride(frame)


# Whether nobody on foot is in the hearse's sides, and the coffin leaves it only through the back.
func _keeps_clear(taxi: DriveTaxi, crew: BearerCrew) -> bool:
	for bearer in crew._bearers:
		if bearer.is_seated or bearer.is_inside or bearer.seat.holds_figure() or not bearer.figure.visible:
			continue
		var at := taxi.van.affine_inverse() * bearer.at
		if absf(at.x) < 1.0 and absf(at.z) < 2.95:
			print("in the hearse: ", at)
			return false
	# The coffin's ends: in the hearse's own room only straight behind its door.
	if crew._coffin.visible:
		var box := taxi.van.affine_inverse() * crew._coffin.global_transform
		for end: float in [-Facts.COFFIN_HALF_M, 0.0, Facts.COFFIN_HALF_M]:
			var at := box * Vector3(0.0, 0.0, end)
			if absf(at.z) < 2.85 and absf(at.x) < 0.95 and absf(at.x) > 0.15:
				print("through the side: ", at)
				return false
	return true


func _run() -> void:
	var city := City.new()
	root.add_child(city)
	var taxi := DriveTaxi.new()
	taxi.simulation_node = city
	taxi.obstacles = DriveObstacles.new()
	taxi.obstacles.begin(city, self, Vector2.ZERO)
	root.add_child(taxi)
	var layer := CanvasLayer.new()
	root.add_child(layer)
	var lines: Array[String] = []
	taxi.told.connect(func(line: String) -> void: lines.append(line))
	taxi.serve(DriveTaxi.Work.HEARSE)
	taxi.begin(layer)
	taxi.set_process(false)
	var phone: Control = taxi._phone
	phone.is_on = true
	if taxi.state == DriveTaxi.State.OFF:
		taxi._start()
		taxi.set_process(false)
	var hearse := taxi.hearse

	city.busy = true
	_drive(taxi, 0.0, 0.0, 1.0)
	expect(not city.drives and phone.offers.is_empty(), "a busy simulation is told later")
	city.busy = false
	_drive(taxi, 0.0, 0.0, 1.0)
	expect(city.drives, "the city leaves a body to the player")
	expect(phone.offers.is_empty() and phone.when_empty == "Nobody is waiting right now", "nobody died, no job")
	city.has_cemetery = false
	_drive(taxi, 0.0, 0.0, 6.0)
	expect(phone.when_empty == "The city has no cemetery", "a city without one says so")
	city.has_cemetery = true
	city.dead = [7]
	_drive(taxi, 0.0, 0.0, 6.0)
	expect(phone.offers.size() == 1 and phone.offers[0]["fare"] > 0, "someone died, a job: %s" % [phone.offers])
	if phone.offers.is_empty():
		quit(1)
		return

	# Taken by the city's hearse, given up, and taken again.
	var offer: Dictionary = phone.offers[0]
	city.dead = []
	taxi._take(offer)
	_drive(taxi, 0.0, 0.0, 0.2)
	expect(taxi.state == DriveTaxi.State.LOOKING and lines.size() == 1, "one already fetched is no job, said once: %s" % [lines])
	city.dead = [7]
	city.busy = true
	taxi._take(offer)
	_drive(taxi, 0.0, 0.0, 0.2)
	city.busy = false
	_drive(taxi, 0.0, 0.0, 0.2)
	expect(taxi.state == DriveTaxi.State.FETCHING and city.taken == 7, "the player has them")
	expect(taxi.let_out() and taxi.state == DriveTaxi.State.LOOKING, "it can be given up")
	_drive(taxi, 0.0, 0.0, 0.2)
	expect(city.dead == [7] and city.returned == 1, "and they wait again")

	taxi._take(offer)
	_drive(taxi, 0.0, 0.0, 0.2)
	_drive(taxi, 300.0, 10.0, 0.5)
	expect(taxi.state == DriveTaxi.State.FETCHING, "driving past fetches nobody")
	_drive(taxi, 300.0, 0.0, 0.5)
	expect(hearse.step == hearse.Step.LOADING, "stopping there does")
	var crew: BearerCrew = hearse._crew
	var clear := true
	var was_inside := false
	var held := true
	var spent := 0.0
	while hearse.step == hearse.Step.LOADING and spent < 120.0:
		_drive(taxi, 300.0, 0.0)
		spent += STEP_S
		clear = clear and _keeps_clear(taxi, crew)
		was_inside = was_inside or crew.stage == BearerCrew.Stage.INSIDE
		held = held and (crew.stage in [BearerCrew.Stage.SEEKING, BearerCrew.Stage.SEATED] or taxi.holds_still())
	expect(was_inside and clear and held, "they go in, round the hearse, which waits (%s %s %s)" % [was_inside, clear, held])
	expect(taxi.hearse.step == hearse.Step.TO_CEMETERY and crew._coffin.visible, "the coffin is in after %.0f s, stage %s" % [spent, crew.stage])
	expect(spent < 75.0, "it does not take for ever: %.0f s" % spent)
	expect(hearse.gate == 0.0 and hearse.doors() == Vector2.ZERO and not hearse.driver_is_out(), "all is shut")
	expect(crew._coffin.global_position.distance_to(taxi.van * Facts.COFFIN_REST) < 0.01, "it rests on the deck")

	# Calmly there.
	for i in 40:
		hearse.swayed(STEP_S, 4.0, 5.0)
	_drive(taxi, 600.0, 15.0, 1.0)
	expect(hearse.is_calm(), "an ordinary bend is calm")
	_drive(taxi, 900.0, 0.0, 0.5)
	expect(hearse.step == hearse.Step.UNLOADING, "at the cemetery they get out")
	spent = 0.0
	clear = true
	while hearse.step == hearse.Step.UNLOADING and spent < 120.0:
		_drive(taxi, 900.0, 0.0)
		spent += STEP_S
		clear = clear and _keeps_clear(taxi, crew)
	expect(clear and spent < 60.0, "they carry it off after %.0f s, stage %s" % [spent, crew.stage])
	_drive(taxi, 900.0, 0.0, 0.1)
	expect(city.buried == 1 and city.taken == 0 and city.dead.is_empty(), "one is buried")
	expect(taxi.earned == offer["fare"] and not taxi.holds_still(), "a calm drive pays, and it may go on")
	expect(hearse.driver_is_out(), "nobody is at the wheel yet")
	_drive(taxi, 905.0, 5.0, 0.1)
	expect(not hearse.driver_is_out() and hearse._gone.size() == 1, "driven on, someone is")
	_drive(taxi, 905.0, 0.0, 40.0)
	expect(hearse._gone.is_empty(), "they went in with it")

	# A rough one: buried all the same, unpaid.
	lines.clear()
	city.dead = [8]
	taxi._offers_s = INF
	_drive(taxi, 0.0, 0.0, 0.2)
	taxi._take(phone.offers[0])
	_drive(taxi, 0.0, 0.0, 0.2)
	taxi.knocked(30.0)
	expect(hearse.is_calm(), "with nobody aboard nothing counts")
	_drive(taxi, 300.0, 0.0, 80.0)
	expect(hearse.step == hearse.Step.TO_CEMETERY, "a second one is fetched")
	taxi.knocked(8.5)
	taxi.knocked(8.5)
	expect(not hearse.is_calm() and lines.size() == 1, "it says so once: %s" % [lines])
	_drive(taxi, 900.0, 0.0, 60.0)
	expect(city.buried == 2 and taxi.earned == offer["fare"], "buried all the same, unpaid")

	# A crash throws the coffin out; it is fetched from the street, and buried unpaid.
	lines.clear()
	city.dead = [10]
	taxi._offers_s = INF
	_drive(taxi, 0.0, 0.0, 0.2)
	taxi._take(phone.offers[0])
	_drive(taxi, 0.0, 0.0, 0.2)
	_drive(taxi, 300.0, 0.0, 80.0)
	expect(hearse.step == hearse.Step.TO_CEMETERY, "a coffin to lose")
	crew = hearse._crew
	taxi.knocked(14.0)
	expect(hearse.step == hearse.Step.SPILT and lines == ["The coffin slid out"], "a crash throws it out: %s" % [lines])
	_drive(taxi, 300.0, 0.0, 0.3)
	expect(hearse.gate == 1.0 and not taxi.holds_still(), "the tailgate is up, and it may still be driven")
	_drive(taxi, 300.0, 3.0, 6.0)
	var lies := crew.loose_at()
	expect(crew.has_come_to_rest() and lies.y < 0.01 and lies.x < 295.0 and lies.x > 284.0, "it slid down the street: %s" % lies)
	expect(hearse.step == hearse.Step.SPILT, "nobody gets out of a hearse that moves")
	expect(hearse.room_behind_m() > 4.0, "the traffic keeps clear of it")
	_drive(taxi, 300.0, 0.0, 1.5)
	expect(hearse.step == hearse.Step.RELOADING, "standing, they go back for it")
	spent = 0.0
	clear = true
	var lifted := false
	var most_step := 0.0
	var was_at := crew._coffin.global_position
	while hearse.step == hearse.Step.RELOADING and spent < 90.0:
		_drive(taxi, 300.0, 0.0)
		spent += STEP_S
		clear = clear and _keeps_clear(taxi, crew)
		lifted = lifted or crew.stage == BearerCrew.Stage.LIFTING
		most_step = maxf(most_step, crew._coffin.global_position.distance_to(was_at))
		was_at = crew._coffin.global_position
	expect(clear and lifted and crew.has_coffin_aboard(), "it is lifted and loaded again after %.0f s, stage %s" % [spent, crew.stage])
	expect(most_step < 0.2, "and never jumps: %.2f m" % most_step)
	expect(hearse.gate == 0.0 and hearse.room_behind_m() == 0.0, "all is shut again")
	_drive(taxi, 900.0, 0.0, 60.0)
	expect(city.buried == 3 and taxi.earned == offer["fare"], "buried all the same, unpaid")

	# Another vehicle ends it, and the city has its dead back.
	city.dead = [9]
	taxi._offers_s = INF
	_drive(taxi, 0.0, 0.0, 0.2)
	taxi._take(phone.offers[0])
	_drive(taxi, 0.0, 0.0, 0.2)
	expect(city.taken == 9, "a third")
	taxi.serve(DriveTaxi.Work.TAXI)
	hearse._process(STEP_S)
	hearse._process(STEP_S)
	expect(not city.drives and city.dead == [9] and city.taken == 0, "the city fetches them itself then")
	taxi.end()

	# From the city's phone: the body is taken before the hearse is there, though the jobs are off.
	phone.is_on = false
	taxi.serve(DriveTaxi.Work.HEARSE)
	taxi.begin(layer)
	var dead: Dictionary = city.get_waiting_dead(Vector3.ZERO, 1)["dead"][0]
	expect(city.take_dead(dead["home_key"], dead["cemetery_key"]) == 1, "taken from the city view")
	taxi.go_for_dead(dead)
	taxi.set_process(false)
	_drive(taxi, 900.0, 0.0, 0.2)
	expect(taxi.on_job() and taxi.state == DriveTaxi.State.FETCHING and city.drives and city.taken == 9, "off to the home at once")
	taxi.end()
	hearse._process(STEP_S)
	hearse._process(STEP_S)
	expect(not city.drives and city.dead == [9] and city.taken == 0, "and given back when the player leaves")
	print("hearse_round_test: %s" % ("OK" if failures == 0 else "%d failures" % failures))
	quit(1 if failures else 0)
