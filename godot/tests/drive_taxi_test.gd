# SPDX-License-Identifier: GPL-3.0-or-later

## Drive mode's taxi (docs/vehicles.md "Jobs"): who waves, getting in, the way, the pay, and whom the
## simulation is told not to draw.
extends SceneTree

const DriveTaxi := preload("res://scripts/tools/drive_taxi.gd")
const DriftMeter := preload("res://scripts/tools/drift_meter.gd")
const HelicopterBody := preload("res://scripts/tools/helicopter_body.gd")
const DriveObstacles := preload("res://scripts/tools/drive_obstacles.gd")
const MedicCrew := preload("res://scripts/tools/medic_crew.gd")
const GarbageBins := preload("res://scripts/renderers/garbage_bins.gd")
const FootWay := preload("res://scripts/tools/foot_way.gd")
const LoadingBay := preload("res://scripts/tools/loading_bay.gd")

var failures := 0


class City extends Node:
	var busy := false
	var riders := PackedInt64Array()
	var walking := PackedInt64Array([1, 2, 3])
	var routes := 0
	var hospital := {}
	func fare(id: int, x: float) -> Dictionary:
		var row := PackedFloat32Array([1, 0, 0, x, 0, 1, 0, 0, 0, 0, 1, 5, 0.2, 0.4, 0, 0])
		return {"id": id, "walks": id != 4, "way": PackedVector3Array([Vector3(400, 0, 6), Vector3(404, 0, 6), Vector3(404, 0, 20)]), "stop": Vector3(x, 0, 2), "type": 0, "row": row,
			"place": "Small Barber 1", "home": ""}
	func get_taxi_fares(_near: Vector3, _radius: float, _trip: float, _most: int) -> Variant:
		return false if busy else [fare(4, 35.0), fare(1, 40.0), fare(3, 130.0)]
	func get_taxi_route(from: Vector3, _to: Vector3) -> Variant:
		routes += 1
		return {"length_m": 400.0 - from.x, "points": PackedVector3Array([from, Vector3(400, 0, 2)])}
	func get_world_surface_height(_at: Vector2) -> float:
		return 0.0
	# The steps before a door at a place, metres over the ground.
	var steps := func(_at: Vector2) -> float: return 0.0
	func get_walked_surface(at: Vector2, from_y: float) -> Vector2:
		return Vector2(get_surface_below(at, from_y) + steps.call(at), steps.call(at))
	func get_surface_below(_at: Vector2, _from_y: float) -> float:
		return 0.0
	# Roads all round, but for a green south of the home at 900.
	func get_drive_ground(at: Vector3) -> String:
		return "meadow" if Rect2(880, 16, 40, 30).has_point(Vector2(at.x, at.z)) else "road"
	func get_camera_water_surface_at(_at: Vector2) -> float:
		return NAN
	func get_terrain_world_size() -> Vector2:
		return Vector2(4000.0, 4000.0)
	func get_delivery_places(_near: Vector3, _radius: float, _most: int) -> Variant:
		if busy:
			return false
		var at := func(id: int, zone: String, place: String, x: float) -> Dictionary:
			return {"id": id, "zone": zone, "place": place, "stop": Vector3(x, 0, 2),
				"way": PackedVector3Array([Vector3(x, 0, 6), Vector3(x, 0, 12)])}
		return [at.call(10, "residential", "House 2", 900.0), at.call(11, "commercial", "Kiosk 1", 300.0),
			at.call(12, "commercial", "Small Barber 1", 320.0), at.call(13, "industrial", "Steel Mill", -500.0)]
	func get_yards_to_sweep(_near: Vector3, _radius: float, _most: int) -> Variant:
		var spots := PackedVector2Array()
		for i in 200:
			spots.append(Vector2(500 + i % 20, 10 + i / 20))
		return false if busy else [{"id": 13, "zone": "industrial", "place": "Steel Mill", "stop": Vector3(500, 0, 2),
			"way": PackedVector3Array([Vector3(500, 0, 6), Vector3(500, 0, 12)]), "spots": spots}]
	func get_nearest_hospital(_near: Vector3) -> Variant:
		return false if busy else hospital
	func set_taxi_riders(ids: PackedInt64Array) -> Variant:
		if busy:
			return false
		riders = ids
		return PackedInt64Array(Array(ids).filter(func(id: int) -> bool: return id in walking))


func _initialize() -> void:
	call_deferred("_run")


func expect(value: bool, message: String) -> void:
	if not value:
		failures += 1
		push_error("drive_taxi_test: " + message)


func _test_drift() -> void:
	var meter := DriftMeter.new()
	var landed: Array[int] = []
	meter.landed.connect(func(points: int) -> void: landed.append(points))
	for i in 20:
		meter.advance(0.1, 0.05, 20.0)
	expect(meter.points == 0.0, "gripping scores nothing")
	for i in 20:
		meter.advance(0.1, 0.6, 15.0)
	expect(meter.points > 0.0 and landed.is_empty(), "a running drift counts")
	meter.advance(0.5, 0.0, 15.0)
	meter.advance(0.1, -0.6, 15.0)
	expect(landed.is_empty(), "a short pause links two")
	meter.advance(1.0, 0.0, 15.0)
	expect(landed.size() == 1 and landed[0] > 150 and meter.points == 0.0, "its end lands it")
	for i in 20:
		meter.advance(0.1, 0.6, 15.0)
	meter.spoil()
	meter.advance(1.0, 0.0, 15.0)
	expect(landed.size() == 1, "a knock loses it")
	for i in 20:
		meter.advance(0.1, 0.6, 15.0)
	meter.advance(0.02, 0.6, 0.5)
	expect(landed.size() == 2, "sliding to a stop lands it at once")


func _test_phone(taxi: DriveTaxi) -> void:
	taxi._offers_s = INF
	taxi.advance(0.1, Vector3(40, 0, 60), 10.0)
	var phone: Control = taxi._phone
	var kinds: Array = phone.offers.map(func(offer: Dictionary) -> String: return offer["kind"])
	expect(kinds == ["food", "goods"], "food from the kiosk and goods from the mill: %s" % [kinds])
	var before := taxi.earned
	taxi.toggle_phone()
	taxi.phone_press()
	expect(taxi.state == DriveTaxi.State.FETCHING and not taxi.phone_open(), "a job is taken")
	expect(taxi._waving.is_empty(), "nobody waves meanwhile")
	taxi.advance(1.0, Vector3(300, 0, 2), 0.0)
	taxi.advance(1.0, Vector3(400, 0, 2), 0.0)
	expect(taxi.state == DriveTaxi.State.RIDING and taxi._customer != null, "the food is in and awaited")
	expect(taxi.rider == null and taxi._customer.at.x == 900.0, "at the customer's kerb")
	taxi._clear_path()
	taxi._path = PackedVector3Array([Vector3(890, 0, 2), Vector3(900, 0, 2)])
	taxi._along = PackedFloat32Array([0.0, 10.0])
	taxi.advance(1.0, Vector3(900, 0, 2), 0.0)
	expect(taxi.earned > before and taxi._customer == null, "it is paid for")
	taxi.toggle_phone()
	while phone._at < phone._rows():
		taxi.phone_step(1)
	taxi.phone_press()
	expect(taxi.state == DriveTaxi.State.OFF and taxi._waving.is_empty(), "the switch turns all of it off")
	taxi.advance(1.0, Vector3.ZERO, 10.0)
	expect(taxi._waving.is_empty() and phone._rows() == 0, "and nobody waves")
	taxi.phone_press()
	expect(taxi.state == DriveTaxi.State.LOOKING, "and on again")
	taxi.toggle_phone()


func _test_ambulance(taxi: DriveTaxi, city: City) -> void:
	var phone: Control = taxi._phone
	# No call is cut in the phone, nor what it says with none.
	for title in DriveTaxi.AILMENTS:
		expect(phone._width(title, 19) <= phone.title_room("88"), "'%s' is cut in the phone" % title)
	for line: String in ["The city has no hospital", "The hospital has no helipad", "Listening for calls",
			"No open ground near a call"]:
		expect(phone._width(line, 18) <= phone._row_box(0).size.x - 24.0, "'%s' is wider than the phone" % line)
	taxi.serve(DriveTaxi.Work.AMBULANCE)
	taxi.advance(1.0, Vector3(40, 0, 60), 10.0)
	expect(taxi._waving.is_empty(), "nobody waves for an ambulance")
	expect(phone.offers.is_empty() and phone.when_empty.contains("hospital"), "no hospital, no calls, and why")
	city.hospital = {"id": 20, "zone": "healthcare", "place": "Hospital", "stop": Vector3(400, 0, 2),
		"way": PackedVector3Array([Vector3(400, 0, 6), Vector3(400, 0, 20)]),
		"yard": PackedVector3Array([Vector3(410, 0, 6), Vector3(410, 0, 40), Vector3(405, 0, 33), Vector3(403, 0, 33)])}
	taxi._offers_s = INF
	taxi.advance(1.0, Vector3(40, 0, 60), 10.0)
	expect(not phone.offers.is_empty() and phone.offers.all(func(offer: Dictionary) -> bool:
		return offer["kind"] == "patient"), "only emergency calls")
	var before := taxi.earned
	var call: Dictionary = phone.offers[0]
	call["care"] = MedicCrew.Care.STRETCHER
	taxi._take(call)
	expect(taxi._waving.size() == 1 and taxi._waving[0].ill and taxi._helper != null, "the patient waits with someone")
	taxi.advance(1.0, call["from"], 0.0)
	taxi._path = PackedVector3Array([call["from"], call["from"] + Vector3.RIGHT * 0.1])
	taxi._along = PackedFloat32Array([0.0, 0.1])
	taxi.advance(1.0, call["from"], 0.0)
	expect(taxi.state == DriveTaxi.State.BOARDING and taxi._helper != null, "the patient gets in, the other stays to watch")
	expect(taxi.on_job(), "the blue lights run on a call")
	var carried := false
	var clear := true
	var opened := 0.0
	for i in 1200:
		taxi.advance(0.05, call["from"], 0.0)
		taxi._process(0.05)
		carried = carried or (taxi._crew != null and taxi._crew.holds(taxi.rider))
		clear = clear and _keeps_clear(taxi)
		opened = maxf(opened, taxi.rear_open)
		if taxi.state == DriveTaxi.State.RIDING:
			break
	expect(carried and taxi._crew == null, "the medics fetch the patient on the stretcher")
	expect(clear, "nobody walks through the ambulance")
	expect(opened == 1.0 and taxi.rear_open <= 0.02, "its rear doors open and shut")
	expect(taxi.state == DriveTaxi.State.RIDING and taxi._ride_s >= 1.0, "the drive there counted")
	taxi.advance(2.0, Vector3(300, 0, 2), 5.0)
	expect(taxi._path[-1].distance_to(Vector3(410, 0, 40)) < 0.1, "the way leads into the yard")
	taxi.advance(2.0, Vector3(400, 0, 2), 0.0)
	expect(taxi.earned == before, "on the street nobody pays")
	taxi._heading = Vector3.BACK
	taxi.advance(1.0, Vector3(410, 0, 40), 0.0)
	expect(taxi.earned > before and taxi.state == DriveTaxi.State.LOOKING, "the hospital pays")
	expect(not taxi.on_job(), "and rest without one")
	expect(taxi._crews.size() == 1, "they wheel the patient in")
	for i in 600:
		taxi._process(0.05)
		clear = clear and _keeps_clear(taxi)
	expect(clear, "clear of the ambulance there too")
	expect(taxi._crews.is_empty(), "and are gone behind the door")
	_test_on_foot(taxi, call)
	_test_well(taxi, call)
	taxi._take(call)
	taxi.serve(DriveTaxi.Work.TAXI)
	expect(taxi.state == DriveTaxi.State.LOOKING and taxi._waving.is_empty() and taxi._helper == null,
		"another vehicle ends the call")


# Takes `call` and stops at its kerb.
func _answer(taxi: DriveTaxi, call: Dictionary) -> void:
	taxi._take(call)
	taxi.advance(1.0, call["from"], 0.0)
	taxi._path = PackedVector3Array([call["from"], call["from"] + Vector3.RIGHT * 0.1])
	taxi._along = PackedFloat32Array([0.0, 0.1])
	taxi.advance(1.0, call["from"], 0.0)
	expect(taxi.state == DriveTaxi.State.BOARDING, "the medics set out")


# A patient who walks in between the medics, and what a hard drive does to them.
func _test_on_foot(taxi: DriveTaxi, call: Dictionary) -> void:
	call["care"] = MedicCrew.Care.WALKS
	_answer(taxi, call)
	var closest := INF
	var clear := true
	var stays := true
	for i in 1600:
		taxi.advance(0.05, call["from"], 0.0)
		taxi._process(0.05)
		clear = clear and _keeps_clear(taxi)
		if taxi._crew != null and taxi._crew.holds(taxi.rider):
			stays = stays and not taxi._crew._stretcher.visible and not taxi.bay_is_empty
			for medic in taxi._crew._medics:
				closest = minf(closest, medic.position.distance_to(taxi.rider.figure.position))
		if taxi.state == DriveTaxi.State.RIDING:
			break
	expect(taxi.state == DriveTaxi.State.RIDING and clear, "a patient walks in")
	expect(stays, "the stretcher stays in the ambulance")
	expect(closest > 0.45, "between the medics, not through one (%.2f m)" % closest)
	expect(taxi.health == 1.0, "and is no worse for it")
	var full := taxi._pay_now()
	taxi.knocked(1.5)
	expect(taxi.health == 1.0, "a touch does no harm")
	taxi.knocked(10.0)
	var after := taxi.health
	expect(after < 0.9 and after > 0.6, "a crash does (%.2f)" % after)
	taxi._speed = 14.0
	taxi.shaken(2.0, true)
	expect(taxi.health < after, "and so do the woods")
	expect(taxi._pay_now() < full, "for less pay")
	var had := taxi.earned
	for i in 20:
		taxi.knocked(30.0)
	expect(taxi.health == 0.0 and taxi.state == DriveTaxi.State.LOOKING and taxi.rider == null and taxi.earned == had,
		"at nothing the job has failed, unpaid")
	expect(taxi._hud._pop_failed and taxi._hud._pop_note == DriveTaxi.PATIENT_WHY, "and the player reads so")
	taxi._stop_work()
	taxi._start()


# One who is well stays at home; the medics come back alone, also to an ambulance that drove off.
func _test_well(taxi: DriveTaxi, call: Dictionary) -> void:
	call["care"] = MedicCrew.Care.WELL
	_answer(taxi, call)
	var before := taxi.earned
	for i in 1600:
		taxi.advance(0.05, call["from"], 0.0)
		taxi._process(0.05)
		if taxi.rider == null:
			break
	expect(taxi.rider == null and taxi._crew != null and not taxi._leaving.is_empty(), "one who is well goes back in")
	var away: Vector3 = call["from"] + Vector3(60, 0, 0)
	for i in 100:
		taxi.advance(0.05, away, 0.0)
		taxi._process(0.05)
	expect(taxi.state == DriveTaxi.State.BOARDING and taxi._crew_waits and taxi.earned == before, "the medics wait for it")
	for i in 1600:
		taxi.advance(0.05, call["from"], 0.0)
		taxi._process(0.05)
		if taxi.state == DriveTaxi.State.LOOKING:
			break
	expect(taxi.state == DriveTaxi.State.LOOKING and taxi._crew == null and taxi.earned > before, "and the visit pays")


# The medics come out only where nothing stands behind the machine, on the side that is clear.
func _test_room_behind(city: Node) -> void:
	for bay: LoadingBay in [LoadingBay.ambulance(Transform3D.IDENTITY), LoadingBay.helicopter(Transform3D.IDENTITY)]:
		var obstacles := DriveObstacles.new()
		obstacles.begin(city, self, Vector2.ZERO)
		var free := bay.open_doors(obstacles)
		expect(free == bay.doors(), "they come out on open ground")
		if free.size() == 2:
			_hedge(obstacles, Vector2(2.4, 1), Vector2(2.4, 9))
			var left := bay.open_doors(obstacles)
			expect(left.size() == 1 and left[0].x < 0.0, "beside a hedge on the other side (%s)" % left)
		_hedge(obstacles, Vector2(-8, 4), Vector2(8, 4))
		expect(bay.open_doors(obstacles).is_empty(), "not through a hedge behind it")


# A hedge from `a` to `b`, in every square of `obstacles` near it.
# Too many crashes, and a dirty car: what the passenger says and pays.
func _test_passenger(city: City) -> void:
	var taxi := DriveTaxi.new()
	taxi.simulation_node = city
	root.add_child(taxi)
	var layer := CanvasLayer.new()
	root.add_child(layer)
	taxi.begin(layer)
	var lines: Array[String] = []
	taxi.said.connect(func(line: String) -> void: lines.append(line))
	taxi.rider = taxi._make_person(city.fare(1, 40.0), city.fare(1, 40.0)["row"], Vector3(40, 0, 5))
	taxi._fare = 10
	taxi._set_off("Aino", "Barber", taxi.rider.way[0])
	taxi._ride_s = 1000.0
	taxi.knocked(40.0)
	taxi.advance(0.1, Vector3(60, 0, 2), 10.0)
	expect(lines.is_empty() and taxi._pay_now() == 10, "one crash is forgiven")
	taxi.car_dirt = 0.45
	taxi.advance(0.1, Vector3(60, 0, 2), 10.0)
	expect(lines.is_empty() and taxi._pay_now() == 10, "nobody minds road dust")
	taxi.car_dirt = 1.0
	taxi.advance(0.1, Vector3(60, 0, 2), 10.0)
	taxi.advance(0.1, Vector3(60, 0, 2), 10.0)
	expect(lines.size() == 1 and taxi._pay_now() == 6, "a filthy car gets one remark and less pay")
	taxi.car_dirt = 0.0
	expect(taxi._pay_now() == 10, "a wash on the way makes up for it")
	taxi.knocked(20.0)
	taxi.advance(0.1, Vector3(60, 0, 2), 10.0)
	expect(taxi.rider != null and lines.size() == 1, "nobody gets out of a moving car")
	var had_earned := taxi.earned
	for i in 5:
		taxi.advance(0.1, Vector3(60, 0, 2), 0.0)
	expect(lines.size() == 2 and lines[-1] == DriveTaxi.ENOUGH_LINE, "after the second they have had enough")
	expect(taxi.rider == null and taxi.earned == had_earned and taxi.state == DriveTaxi.State.LOOKING and taxi._hud._pop_failed,
		"and the job ends there, unpaid")
	# Flights and yards start without _set_off().
	taxi.state = DriveTaxi.State.RIDING
	expect(taxi._pay_now() > 0, "and a job of another kind does not fail with it")
	taxi._finish()
	# Let out beside a house they go in there, and the player reads that the job is off.
	var told: Array[String] = []
	taxi.told.connect(func(line: String) -> void: told.append(line))
	taxi.rider = taxi._make_person(city.fare(1, 40.0), city.fare(1, 40.0)["row"], Vector3(290, 0, 2))
	var let: DriveTaxi.Person = taxi.rider
	taxi._set_off("Aino", "Barber", taxi.rider.way[0])
	taxi._car = Vector3(290, 0, 2)
	taxi._heading = Vector3(1, 0, 0)
	expect(taxi.let_out() and told == ["Job cancelled"] and taxi.earned == had_earned, "a ride can be cancelled: %s" % [told])
	expect(let.way.size() == 2 and let.way[0].x == 300.0, "they make for the nearest door")
	for i in 400:
		taxi._process(0.1)
	expect(taxi._leaving.is_empty(), "and nobody is left on the pavement")
	# Far from any door they walk off and fade away.
	taxi.rider = taxi._make_person(city.fare(1, 40.0), city.fare(1, 40.0)["row"], Vector3(1500, 0, 2))
	let = taxi.rider
	taxi._set_off("Aino", "Barber", taxi.rider.way[0])
	taxi._car = Vector3(1500, 0, 2)
	expect(taxi.let_out() and let.way.is_empty(), "there is no door out here")
	taxi._process(0.1)
	expect(not taxi._leaving.is_empty() and let.figure._mesh.transparency == 0.0, "they are seen walking off")
	for i in 100:
		taxi._process(0.1)
	expect(taxi._leaving.is_empty(), "and do not stand about in the road")
	taxi.rider = taxi._make_person(city.fare(1, 40.0), city.fare(1, 40.0)["row"], Vector3(40, 0, 5))
	taxi._set_off("Aino", "Barber", taxi.rider.way[0])
	expect(taxi._pay_now() > 0, "the next one pays again")
	taxi.end()
	taxi.queue_free()
	layer.queue_free()


func _test_bins(city: City) -> void:
	var bins := GarbageBins.new(city)
	bins.name = "GarbageBins"
	root.add_child(bins)
	bins.set_process(false)
	# One across the edge of two squares, turned a quarter.
	var rows := PackedFloat32Array([4.1, 0.0, 9.0, PI * 0.5, 2.0, 0.0])
	bins._view.put(Vector2i.ZERO, {"bins": rows, "ids": PackedInt64Array([7, 0]), "falls": {}, "litter": {}}, 0)
	var obstacles := DriveObstacles.new()
	obstacles.begin(city, self, Vector2.ZERO)
	expect(not obstacles.hit(Vector2(3.6, 9.0), 0.3, 0.0).is_empty(), "a garbage bin is solid")
	expect(not obstacles.hit(Vector2(4.1, 9.8), 0.3, 0.0).is_empty(), "as long as it is turned")
	expect(obstacles.hit(Vector2(3.2, 9.0), 0.3, 0.0).is_empty(), "and no larger")
	bins.take(Vector3(4.1, 0.0, 9.0))
	expect(obstacles.hit(Vector2(3.6, 9.0), 0.3, 0.0).is_empty(), "nothing stands where one was taken from")
	bins.take(Vector3(4.1, 0.0, 9.0), false)
	expect(not obstacles.hit(Vector2(3.6, 9.0), 0.3, 0.0).is_empty(), "until it is back")
	bins._view.put(Vector2i.ZERO, {"bins": PackedFloat32Array(), "ids": PackedInt64Array(), "falls": {}, "litter": {}}, 0)
	expect(bins.solid_at(Vector2(3.6, 9.0)).is_empty() and obstacles.hit(Vector2(3.6, 9.0), 0.3, 0.0).is_empty(), "and gone with its house")
	root.remove_child(bins)
	bins.free()


# The street sweeper takes nobody, but yards to clean.
func _test_yard(taxi: DriveTaxi) -> void:
	var swept := {}
	taxi.is_swept = func(at: Vector2) -> bool: return swept.has(at)
	taxi.serve(DriveTaxi.Work.YARDS)
	for i in 120:
		taxi.advance(0.05, Vector3.ZERO, 0.0)
	expect(taxi._waving.is_empty() and not taxi.on_job(), "no one waves at a sweeper")
	expect(taxi._phone.offers.size() == 1 and taxi._phone.offers[0]["title"] == "Steel Mill", "a dirty yard is on the phone")
	var offer := taxi._phone.offers[0]
	taxi._take(offer)
	taxi.advance(0.1, Vector3(300, 0, 2), 4.0)
	expect(taxi.state == DriveTaxi.State.FETCHING, "first the way there")
	taxi.advance(0.1, Vector3(500, 0, 2), 4.0)
	expect(taxi.state == DriveTaxi.State.RIDING, "at the gate the work begins")
	var had := taxi.earned
	for i in 150:
		swept[offer["spots"][i]] = true
	for i in 5:
		taxi.advance(0.1, Vector3(500, 0, 10), 2.0)
	expect(taxi._swept == 150 and taxi.earned == had, "what is swept counts, half a yard does not pay")
	for i in 170:
		swept[offer["spots"][i]] = true
	for i in 5:
		taxi.advance(0.1, Vector3(500, 0, 10), 2.0)
	expect(taxi.earned == had + offer["fare"] and not taxi.on_job(), "a clean one does, once")
	taxi._offers_s = INF
	taxi.advance(0.1, Vector3.ZERO, 0.0)
	expect(taxi._phone.offers.is_empty(), "and is not offered again")


func _hedge(obstacles: DriveObstacles, a: Vector2, b: Vector2) -> void:
	var along := (b - a) * 0.5
	var hedge := obstacles._box((a + b) * 0.5, along, along.orthogonal().normalized() * 0.45, 0.0)
	hedge.is_hedge = true
	obstacles._add(hedge, obstacles._key((a + b) * 0.5))


func _test_way_on_foot(city: City) -> void:
	var obstacles := DriveObstacles.new()
	obstacles.begin(city, self, Vector2.ZERO)
	_hedge(obstacles, Vector2(-12, 5), Vector2(6, 5))
	var way := FootWay.new(city, obstacles, Vector3.ZERO, PackedVector3Array([Vector3(0, 0, 10)]))
	while not way.search(1000):
		pass
	expect(way.points.size() > 2 and way.points[-1].distance_to(Vector3(0, 0, 10)) < 0.01, "a way round the hedge")
	for i in way.points.size() - 1:
		for k in 40:
			var at := way.points[i].lerp(way.points[i + 1], k / 40.0)
			expect(obstacles.hit(Vector2(at.x, at.z), 0.25, 0.0).is_empty(), "never through it")
	# With the ground known beforehand it is found sooner, and still not through what came since.
	var ground := FootWay.survey(city, obstacles, Vector3.ZERO, 20.0)
	while not ground.search(1000):
		pass
	expect(ground.points.is_empty() and ground._floors.size() > 1500, "the ground round someone is tested")
	for blocked in [false, true]:
		if blocked:
			obstacles._add(obstacles._circle(Vector2(way.points[1].x, way.points[1].z), 0.5, 0.0),
				obstacles._key(Vector2(way.points[1].x, way.points[1].z)))
		var again := FootWay.new(city, obstacles, Vector3.ZERO, PackedVector3Array([Vector3(0, 0, 10)]))
		again.know(ground)
		while not again.search(1000):
			pass
		expect(again.points.size() > 2, "a way over known ground")
		for i in again.points.size() - 1:
			for k in 40:
				var at := again.points[i].lerp(again.points[i + 1], k / 40.0)
				expect(obstacles.hit(Vector2(at.x, at.z), 0.25, 0.0).is_empty(), "never through a thing on known ground")
	for wall: Array in [[Vector2(-12, 5), Vector2(-12, 20)], [Vector2(6, 5), Vector2(6, 20)], [Vector2(-12, 20), Vector2(6, 20)]]:
		_hedge(obstacles, wall[0], wall[1])
	way = FootWay.new(city, obstacles, Vector3.ZERO, PackedVector3Array([Vector3(0, 0, 10)]))
	while not way.search(1000):
		pass
	expect(way.points.is_empty(), "and none into a closed yard")


func _test_by_air(city: City) -> void:
	var taxi := DriveTaxi.new()
	taxi.simulation_node = city
	taxi.obstacles = DriveObstacles.new()
	taxi.obstacles.begin(city, self, Vector2.ZERO)
	root.add_child(taxi)
	var layer := CanvasLayer.new()
	root.add_child(layer)
	var lines: Array[String] = []
	taxi.told.connect(func(line: String) -> void: lines.append(line))
	var machine := HelicopterBody.new(city, taxi.obstacles)
	root.add_child(machine)
	machine.stand(Vector3(100, 0, 100), 0.0, true)
	taxi.serve(DriveTaxi.Work.HELICOPTER)
	taxi.begin(layer)
	var phone: Control = taxi._phone
	var pads := city.hospital
	city.hospital = {}
	taxi.advance_flight(0.1, machine)
	expect(phone.offers.is_empty() and phone.when_empty.contains("no hospital"), "no hospital, no calls")
	city.hospital = pads
	city.hospital["pads"] = PackedVector3Array()
	taxi._offers_s = INF
	taxi.advance_flight(0.1, machine)
	expect(phone.when_empty.contains("no helipad"), "a hospital without a helipad says so")
	city.hospital["pads"] = PackedVector3Array([Vector3(100, 0, 100), Vector3(100, 0, 115)])
	taxi._offers_s = INF
	for i in 3000:
		taxi.advance_flight(0.01, machine)
		if not taxi._flight.is_looking():
			break
	expect(phone.offers.size() == 1 and phone.offers[0]["door"]["id"] == 10, "only the home beside the green calls: %s" % [phone.offers])
	if phone.offers.is_empty():
		return
	var call: Dictionary = phone.offers[0]
	taxi._take(call)
	var patient: DriveTaxi.Person = taxi._waving[0]
	expect(taxi._flight.mark.visible and taxi._flight.mark.position == patient.at, "the mark stands over them")
	expect(taxi._times() == 3, "the time starts at three times")

	# Too far, then beside a closed yard, then where they can walk.
	var step := func(seconds: float) -> void:
		for i in int(seconds * 20.0):
			taxi.advance_flight(0.05, machine)
			taxi._process(0.05)
	machine.stand(Vector3(900, 0, 120), 0.0, true)
	step.call(2.0)
	expect(taxi.state == DriveTaxi.State.FETCHING and lines.is_empty(), "too far, nothing happens")
	var closed: Array[Vector2] = [Vector2(892, 9), Vector2(908, 9), Vector2(908, 1), Vector2(892, 1)]
	for i in 4:
		_hedge(taxi.obstacles, closed[i], closed[(i + 1) % 4])
	machine.stand(Vector3(900, 0, 26), 0.0, true)
	step.call(8.0)
	expect(taxi.state == DriveTaxi.State.FETCHING and lines.size() == 1, "shut in, they stay and it says why once: %s" % [lines])
	for cell: Array in taxi.obstacles._cells.values():
		cell.clear()
	machine.on_ground = false
	step.call(0.1)
	machine.on_ground = true
	for i in 600:
		step.call(0.05)
		if taxi._crew.step == MedicCrew.Step.BACK and patient.at.z > 10.0:
			break
	expect(taxi.state == DriveTaxi.State.BOARDING and patient.at.z > 10.0, "they wheel the patient to it (%s)" % patient.at)
	var clock := taxi._ride_s
	step.call(0.5)
	expect(taxi._ride_s == clock, "the time stands still for the medics")
	machine.on_ground = false
	step.call(0.1)
	var left := patient.at
	expect(taxi.state == DriveTaxi.State.FETCHING and taxi._waving == [patient] and taxi._flight.mark.position == left,
		"left behind, they wait there")
	machine.on_ground = true
	var tail := false
	for i in 800:
		step.call(0.05)
		var from := Vector2(patient.at.x - machine.at.x, patient.at.z - machine.at.z)
		tail = tail or (from.y > 5.0 and absf(from.x) < 2.0 and from.y < 8.0)
		if taxi.state == DriveTaxi.State.RIDING:
			break
	expect(taxi.state == DriveTaxi.State.RIDING and not patient.figure.visible and taxi._crew == null, "the patient is in")
	expect(not tail, "the stretcher keeps clear of the tail rotor")
	expect(taxi._tip == DriveTaxi.CLOSE_TIP, "landing close pays more")
	expect(taxi._flight.mark.position == Vector3(100, 0, 100), "the mark stands on the pad")

	var before := taxi.earned
	machine.stand(Vector3(300, 0, 100), 0.0, true)
	step.call(1.0)
	expect(taxi.earned == before, "elsewhere nobody pays")
	machine.stand(Vector3(103, 0, 98), 0.0, true)
	step.call(1.0)
	expect(taxi.earned >= before + call["fare"] and taxi.state == DriveTaxi.State.LOOKING, "the pad pays")
	step.call(1.0)
	expect(taxi._crews.size() == 1 and not taxi._flight.mark.visible, "they get out")
	step.call(30.0)
	expect(taxi._leaving.is_empty() and taxi._crews.is_empty(), "and go in by the door")

	taxi._take(call)
	expect(taxi.let_out() and taxi.state == DriveTaxi.State.LOOKING and taxi._helper == null, "a call can be given up")
	taxi._take(call)
	taxi.serve(DriveTaxi.Work.TAXI)
	expect(taxi.state == DriveTaxi.State.LOOKING and not taxi._flight.mark.visible, "a car ends it")
	taxi.end()


# Whether every medic and the stretcher is outside the ambulance or in the bay between its walls.
func _keeps_clear(taxi: DriveTaxi) -> bool:
	for crew: MedicCrew in taxi._all_crews():
		if not crew.visible:
			continue
		var places := [crew._at]
		for medic in crew._medics:
			places.append(medic.transform.origin)
		for place: Vector3 in places:
			var at := taxi._van_here().affine_inverse() * place
			if absf(at.z) < 2.9 and absf(at.x) < 1.2 and (absf(at.x) > 0.35 or at.z < -0.3):
				print("in the wall: ", at)
				return false
	return true


func _run() -> void:
	var city := City.new()
	var taxi := DriveTaxi.new()
	taxi.simulation_node = city
	taxi.obstacles = DriveObstacles.new()
	taxi.obstacles.begin(city, self, Vector2.ZERO)
	root.add_child(city)
	root.add_child(taxi)
	var layer := CanvasLayer.new()
	root.add_child(layer)
	taxi.begin(layer)
	city.busy = true
	taxi.advance(DriveTaxi.FIRST_S, Vector3.ZERO, 10.0)
	expect(taxi._waving.is_empty(), "a busy simulation is asked again later")
	city.busy = false
	taxi.advance(1.0, Vector3.ZERO, 10.0)
	taxi._process(0.1)
	expect(taxi._waving.size() == 1, "one person waves at a time")
	expect(city.riders == PackedInt64Array([1]), "someone out walking, who is drawn here")

	taxi.advance(1.0, Vector3(40, 0, 2), 12.0)
	expect(taxi.state == DriveTaxi.State.LOOKING, "driving past takes nobody in")
	taxi.advance(1.0, Vector3(40, 0, 2), 0.0)
	expect(taxi.state == DriveTaxi.State.BOARDING and taxi.rider.id == 1, "stopping in the lit lane does")
	expect(taxi._waving.is_empty(), "and nobody waves meanwhile")
	for i in 40:
		taxi.advance(0.1, Vector3(40, 0, 2), 0.0)
	expect(taxi.state == DriveTaxi.State.RIDING, "the passenger is in")
	taxi._process(0.1)
	expect(city.riders == PackedInt64Array([1]), "only the passenger is left undrawn")
	expect(taxi._path_mesh.visible and absf(taxi._along[-1] - 360.0) < 1.0, "the way lies on the road")

	var asked := city.routes
	taxi.advance(2.0, Vector3(200, 0, 2), 15.0)
	taxi.advance(2.0, Vector3(100, 0, 2), 15.0)
	expect(taxi.state == DriveTaxi.State.RIDING and taxi.earned == 0, "nothing is paid on the way")
	expect(city.routes > asked, "off the way it is looked for again")
	taxi.advance(1.0, Vector3(400, 0, 2), 0.0)
	expect(taxi.earned >= DriveTaxi.FARE and taxi.earned <= DriveTaxi.FARE * DriveTaxi.MOST_TIMES, "arriving pays")
	expect(not taxi._path_mesh.visible and taxi._leaving.size() == 1, "the passenger walks off")

	var walker: DriveTaxi.Person = taxi._leaving[0]
	var off := 0.0
	city.steps = func(at: Vector2) -> float: return 0.4 if at.y > 6.2 else 0.0
	while not taxi._leaving.is_empty() and off < 60.0:
		taxi._process(0.1)
		off += 0.1
		if walker.at.z > 6.2:
			expect(absf(walker.at.x - 404.0) < 0.3, "they keep to the way to the door")
			expect(absf(walker.figure.position.y - walker.at.y - 0.4) < 0.001, "up its steps")
		else:
			expect(walker.figure.position.is_equal_approx(walker.at), "on the ground before them")
	city.steps = func(_at: Vector2) -> float: return 0.0
	expect(off < 20.0, "they get there")
	taxi._told = false
	taxi._process(0.1)
	expect(city.riders.has(1), "whoever still walks in the simulation stays undrawn")
	city.walking = PackedInt64Array([3])
	taxi._process(0.1)
	taxi._told = false
	taxi._process(0.1)
	expect(not 1 in taxi._hidden, "until that walk ends")

	taxi._way_m = 600.0
	taxi._ride_s = 1000.0
	expect(taxi._times() == 1 and taxi._hold() == 0.0 and taxi._pay_now() == DriveTaxi.FARE, "a slow drive pays the plain fare")
	taxi._ride_s = 29.0
	expect(taxi._times() == 3 and taxi._hold() < 0.1, "a fast one three times that, until its time runs out")
	taxi._ride_s = 31.0
	expect(taxi._times() == 2 and taxi._hold() > 0.9, "then twice, with a time of its own")
	taxi.top_speed_mps = 25.0
	expect(taxi._times() == 3, "a slower vehicle has longer")
	taxi.top_speed_mps = 50.0
	var place := func(name: String, home := "") -> String: return DriveTaxi.place_name(name, home)
	expect(place.call("Small Barber 1") == "Barber", "a place without its size and number")
	expect(place.call("House 3 Left", "own") == "Home", "their own home")
	expect(place.call("House 3 Left", "other") == "A friend's home", "someone else's")
	expect(place.call("Steel Mill") == "Steel Mill", "a plain name stays")
	expect(place.call("") == "Across town", "a nameless building still reads as somewhere")

	taxi.rider = DriveTaxi.Person.new()
	taxi.rider.name = "Aino"
	taxi.state = DriveTaxi.State.RIDING
	taxi.drifted(1000)
	expect(taxi._tip == 0, "not everyone likes a drift")
	taxi.rider.likes_drifts = true
	taxi.drifted(DriveTaxi.DRIFT_POINTS * 2)
	expect(taxi._tip == 2, "who does tips for it")
	taxi.drifted(100000)
	expect(taxi._tip == DriveTaxi.MOST_DRIFT_TIP, "up to so much a ride")
	taxi.rider = null
	taxi.state = DriveTaxi.State.LOOKING
	_test_drift()
	_test_phone(taxi)
	_test_ambulance(taxi, city)
	_test_passenger(city)
	_test_room_behind(city)
	_test_way_on_foot(city)
	_test_bins(city)
	_test_by_air(city)
	_test_yard(taxi)
	taxi.serve(DriveTaxi.Work.TAXI)
	taxi._hidden.clear()
	taxi._met = true
	taxi.advance(3.0, Vector3.ZERO, 0.0)
	taxi.advance(DriveTaxi.REST_S * 1.5, Vector3.ZERO, 0.0)
	expect(taxi._waving.is_empty(), "after someone waved the next is some way off")
	taxi.advance(0.0, Vector3(DriveTaxi.REST_M * 1.5, 0, 0), 10.0)
	taxi.advance(1.0, Vector3.ZERO, 10.0)
	expect(taxi._waving.size() == 1 and taxi.visible, "a car gets its fares again")
	expect(not taxi.let_out(), "there is nobody to let out")
	taxi.end()
	taxi._process(0.1)
	expect(city.riders.is_empty() and taxi.state == DriveTaxi.State.OFF, "at the end nobody is left undrawn")
	print("drive_taxi_test: %s" % ("OK" if failures == 0 else "%d failures" % failures))
	quit(1 if failures else 0)
