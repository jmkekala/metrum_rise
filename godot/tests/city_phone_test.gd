# SPDX-License-Identifier: GPL-3.0-or-later

## The city's phone: which rows there are and what they say, choosing one, the views, what it must
## not cover, the city's warnings and their bells, that it keeps what the simulation could not tell, and when it rings.
extends SceneTree

const CityPhone := preload("res://scripts/ui/city_phone.gd")
const ToDo := preload("res://scripts/ui/city_to_do.gd")
const Ring := preload("res://scripts/ui/city_ring.gd")

var _failed := 0


class City extends Node:
	var dead := []
	var streets := []
	var no_grave := 0
	var not_fetched := 0
	var no_bed := 0
	var no_ambulance := 0
	var children := 0
	var jobs := 0
	var calls := {"closing": {}, "loss": {}, "shop": {}, "cut_off": {}}
	var jam := {"junctions": PackedInt32Array(), "positions": PackedVector3Array()}
	var stranded := {"positions": PackedVector3Array(), "stranded": 0, "waiting_for_home": 0}
	var figures := {}
	var is_busy := false
	var is_told := false
	var station := {}

	func get_waiting_dead(_near: Vector3, _most: int) -> Variant:
		return false if is_busy else {"has_cemetery": true, "dead": dead}

	func set_player_is_told_of_dead(on: bool) -> bool:
		if not is_busy:
			is_told = on
		return not is_busy

	func get_nearest_waste_station(_near: Vector3) -> Variant:
		return false if is_busy else station

	func get_service_building_assets() -> Array:
		return [{"asset_id": "a:building.government.varikko", "service_class": "government"},
			{"asset_id": "a:building.government.jateasema", "service_class": "government"},
			{"asset_id": "a:building.health.hospital", "service_class": "healthcare"},
			{"asset_id": "a:building.education.university", "service_class": "education"},
			{"asset_id": "a:building.education.school", "service_class": "education"}]

	func get_garbage_overview(_most: int) -> Variant:
		return false if is_busy else {"streets": streets}

	func get_burial_warnings() -> Dictionary:
		return {"no_grave": no_grave, "not_fetched": not_fetched}

	func get_care_warnings() -> Dictionary:
		return {"no_bed": no_bed, "no_ambulance": no_ambulance}

	func get_schooling_warnings() -> Dictionary:
		return {"children": children, "jobs": jobs}

	func get_city_calls() -> Variant:
		return false if is_busy else calls

	func get_gridlock_report() -> Dictionary:
		return jam

	func get_stranded_walkers_report() -> Dictionary:
		return stranded

	func get_growth_overview() -> Dictionary:
		return {"residential": {"figures": figures}, "industrial": {"figures": {"free_lots": 3}}}


func _initialize() -> void:
	_run.call_deferred()


func _expect(ok: bool, what: String) -> void:
	if not ok:
		_failed += 1
		push_error("FAIL: " + what)


func _kinds(phone: CityPhone) -> Array:
	return phone.to_do.rows.map(func(row: Dictionary) -> String: return row["kind"])


func _deeds(phone: CityPhone) -> Array:
	return phone.to_do.rows.map(func(row: Dictionary) -> String: return row["deed"].get("text", ""))


func _click(phone: CityPhone, what: String, which: Variant = null) -> void:
	for target: Array in phone._targets():
		if target[1] == what and (which == null or target[2] == which):
			var event := InputEventMouseButton.new()
			event.button_index = MOUSE_BUTTON_LEFT
			event.pressed = true
			event.position = phone._corner() + target[0].get_center() * phone.UIStyle.ui_scale()
			phone._gui_input(event)
			return
	_expect(false, "the phone has %s" % what)


func _rows(kinds: Array, who := []) -> Array[Dictionary]:
	var rows: Array[Dictionary] = []
	for kind: String in kinds:
		rows.append({"kind": kind, "who": who} if kind == "dead" else {"kind": kind})
	return rows


func _test_ring() -> void:
	var ring := Ring.new()
	ring.settle(0.0)
	_expect(ring.hear(_rows(["bins"]), true, 5.0) == "", "what a loaded city has to do does not ring")
	_expect(ring.hear(_rows(["bins"]), true, 20.0) == "", "nor later")
	_expect(ring.hear(_rows(["dead", "bins", "lots"], [1]), true, 100.0) == "dead", "somebody died")
	_expect(ring.hear(_rows(["dead", "bins"], [1]), true, 104.0) == "", "once")
	_expect(ring.hear(_rows(["dead", "bins"], [2]), true, 300.0) == "", "the next within ten minutes is silent")
	_expect(ring.hear(_rows(["dead", "bins"], [2]), true, 800.0) == "", "and stays so")
	_expect(ring.hear(_rows(["dead", "bins"], [2, 3]), true, 804.0) == "dead", "another after ten minutes rings")
	_expect(ring.hear(_rows(["dead", "bins", "graves"], [2, 3]), true, 830.0) == "", "never two within a minute")
	_expect(ring.hear(_rows(["dead", "bins", "graves"], [2, 3]), true, 865.0) == "graves", "the second waits for it to pass")
	ring = Ring.new()
	_expect(ring.hear(_rows(["dead", "bins"], [1]), true, 100.0) == "dead", "two at once ring once")
	_expect(ring.fresh == (["dead", "bins"] as Array[String]), "and both are news: %s" % [ring.fresh])
	_expect(ring.hear(_rows(["dead", "bins"], [1]), true, 200.0) == "", "for both")
	_expect(ring.hear(_rows(["lots", "shops"]), true, 2000.0) == "", "wishes never ring")
	_expect(ring.fresh.is_empty(), "nor are they news")
	_expect(ring.hear(_rows(["dead"], [5]), false, 3000.0) == "", "not when it may not")
	_expect(ring.fresh == (["dead"] as Array[String]), "which is news all the same")
	_expect(ring.hear(_rows(["dead"], [5]), true, 3004.0) == "", "and it is not made up for")


# The phone down, up for a moment as it rings, and its bell.
func _test_bell(city: City) -> void:
	city.dead = []
	city.streets = []
	city.no_grave = 0
	city.figures = {}
	var phone := CityPhone.new()
	phone.to_do.simulation_node = city
	root.add_child(phone)
	await process_frame
	phone.set_process(false)
	phone.to_do.set_process(false)
	phone._ring = Ring.new()
	phone.to_do.ask()
	_expect(phone.bell_on and city.is_told, "the bell is on, and the cemeteries know it")
	city.streets = [{"at": Vector3.ZERO, "buildings": 9, "days": 3}]
	phone.may_ring = func() -> bool: return false
	phone.to_do.ask()
	_expect(phone._peeked == "", "a fast clock keeps it down")
	phone.may_ring = func() -> bool: return true
	city.no_grave = 1
	phone.to_do.ask()
	_expect(phone._peeked == "graves", "it rings for what is new")
	var leans: Array[bool] = []
	for i in 40:
		phone._process(1.0 / 60.0)
		leans.append(phone._lean != 0.0)
	_expect(leans[5] and not leans[16] and leans[25] and not leans[36], "it shakes as it buzzes, and is still in between")
	var rows := phone._targets().filter(func(target: Array) -> bool: return target[1] == "row")
	_expect(rows.size() == 1 and rows[0][2]["kind"] == "graves" and rows[0][0].position.y == phone.LIST_TOP, "the row it rang for is the one up")
	_expect(phone._up > 100.0 and phone._up < 200.0, "it only peeks")
	for i in 60:
		phone._process(0.1)
	_expect(phone._up == 0.0, "and goes down by itself")
	phone.ring("graves")
	for i in 30:
		phone._process(1.0 / 30.0)
	_click(phone, "row")
	_expect(phone.is_open and phone._chosen == "", "a click on it opens it")
	_click(phone, "bell")
	phone.to_do.ask()
	_expect(not phone.bell_on and not city.is_told, "the bell off: no body waits for the player")
	phone.close()
	city.dead = [{"home": {"id": 3, "stop": Vector3.ZERO}, "home_key": 3}]
	phone._peeked = ""
	phone.to_do.ask()
	_expect(phone._peeked == "" and phone.to_do.rows.size() == 3, "it does not ring, but the row is there")
	phone.open()
	_click(phone, "bell")
	_click(phone, "row", phone.to_do.rows[0])
	var deeds: Array[Dictionary] = []
	phone.deed_chosen.connect(func(row: Dictionary) -> void: deeds.append(row))
	_click(phone, "deed")
	_expect(deeds.size() == 1 and deeds[0]["dead"]["home_key"] == 3, "the button under a row is for the first who died")
	phone.close()
	phone.ring("dead")
	for i in 60:
		phone._process(0.1)
	_expect(phone._up > phone.PEEK + phone.DEED_H * 2.0, "it asks for longer than it tells, with its buttons up")
	_click(phone, "deed")
	_expect(deeds.size() == 2 and not phone.is_open, "yes, without opening it")
	_click(phone, "not_now")
	phone._process(0.1)
	phone.to_do.ask()
	_expect(phone._peek_s <= 0.0 and phone.asks_hearse and city.is_told, "not now asks again another time")
	phone.ring("dead")
	phone._process(0.1)
	_click(phone, "never")
	phone._ring = Ring.new()
	phone._peeked = ""
	city.streets = []
	city.no_grave = 0
	phone.to_do.ask()
	_expect(phone._peeked == "" and not city.is_told and phone.bell_on, "never: the city fetches them, silently")
	city.no_grave = 1
	phone.to_do.ask()
	_expect(phone._peeked == "graves", "and the rest still rings")
	_expect(not phone.has_news(), "no light while it is up")
	phone._peek_s = 0.0
	_expect(phone.has_news(), "a light once it is down unread")
	phone.open(CityPhone.View.CITY)
	phone.close()
	_expect(phone.has_news(), "the City screen does not tell it")
	phone.open()
	phone.close()
	_expect(not phone.has_news(), "read")
	city.streets = [{"at": Vector3.ZERO, "buildings": 9, "days": 3}]
	phone.open()
	_click(phone, "bell")
	_expect(phone._told_s > 0.0 and phone._told[0] == "Phone muted", "the bell says what it did")
	_click(phone, "bell")
	_expect(phone._told[0] == "Phone unmuted", "and back")
	_expect(phone.asks_hearse, "the bell turned on again brings it back")
	city.figures = {"housing_needed": 1, "free_lots": 0}
	phone.to_do.ask()
	_expect(_deeds(phone) == ["Drive the hearse", "Build a waste station", "", "Zone homes"], "what can be done, and no button for what cannot: %s" % [_deeds(phone)])
	_expect(phone.to_do.rows[1]["deed"]["key"] == "a:a:building.government.jateasema", "it picks the station")
	city.station = {"stop": Vector3.ZERO}
	phone.to_do.ask()
	_expect(_deeds(phone)[1] == "Drive the garbage truck", "with a station the truck")
	phone._press("row", phone.to_do.rows[2])
	_expect(not phone._targets().any(func(target: Array) -> bool: return target[1] == "deed"), "no dead button")
	city.is_told = false
	phone.forget_city()
	phone.to_do.ask()
	_expect(city.is_told and not phone.is_open, "another city is told again")
	phone.queue_free()


# What used to stand on a sign over the view: each a row, more than fit scroll, and each can be muted.
func _test_warnings(phone: CityPhone, city: City) -> void:
	city.no_grave = 2
	city.not_fetched = 1
	city.children = 22
	city.no_bed = 14
	city.no_ambulance = 3
	city.jam = {"junctions": PackedInt32Array([4, 9]), "positions": PackedVector3Array([Vector3(3.0, 0.0, 4.0), Vector3.ONE])}
	city.stranded = {"positions": PackedVector3Array([Vector3.ONE]), "stranded": 5, "waiting_for_home": 1}
	city.jobs = 12
	city.calls = {"closing": {"count": 1, "name": "Barber", "at": Vector3(7.0, 0.0, 7.0), "cause": "customers"},
		"loss": {"day": 927.4, "cost": "electricity"}, "shop": {"good": "health_essentials", "density": "medium"},
		"cut_off": {"count": 150, "at": Vector3(9.0, 0.0, 2.0)}}
	phone.to_do.ask()
	_expect(_kinds(phone) == Array(ToDo.KINDS), "every kind has its row, in order: %s" % [_kinds(phone)])
	var said := phone.to_do.rows.map(func(row: Dictionary) -> String: return row["title"] + ": " + row["detail"])
	for line in ["Traffic is stuck: At 2 junctions", "5 can't get home: Waiting on foot, 1 needs a home", "Too few hearses: 1 not fetched in time",
			"Too few hospital beds: 14 ill without a bed", "Too few ambulances: 3 waited a day",
			"Too few schools: 22 without a place", "12 jobs stay empty: Nobody has the schooling", "Barber may close: Too few customers",
			"Losing $927 a day: Biggest cost: electricity", "150 people can't get to work: No way there on foot",
			"People want a pharmacy: No free lots for shops"]:
		_expect(line in said, "it says %s: %s" % [line, said])
	_expect(ToDo.stranded_row({"positions": [], "stranded": 0, "waiting_for_home": 3})["title"] == "3 need a home", "without a home alone")
	var row_of := func(kind: String) -> Dictionary: return phone.to_do.rows[ToDo.KINDS.find(kind)]
	_expect(row_of.call("school")["deed"]["key"] == "a:a:building.education.school", "a school for children, no university")
	for kind in ["beds", "ambulances"]:
		_expect(row_of.call(kind)["deed"] == {"text": "Build a hospital", "page": "buildings", "key": "a:a:building.health.hospital"}, "%s: a hospital mends it" % kind)
	_expect(row_of.call("shops")["deed"]["key"] == "value:5", "the density the shop needs")
	_expect(ToDo.closing_row({"count": 3, "name": "Barber", "at": Vector3.ZERO, "cause": "workers", "workers": 3, "jobs": 16})["detail"] == "One: only 3 of 16 workers", "several")
	_expect(ToDo.closing_row({"count": 1, "name": "Machinery Factory", "at": Vector3.ZERO, "cause": "workers", "workers": 0, "jobs": 16})["title"] == "A business may close", "a long name is left out")
	_expect(row_of.call("cut_off")["at"] == Vector3(9.0, 0.0, 2.0) and row_of.call("cut_off")["deed"] == {"text": "Build a footpath", "page": "roads", "key": "type:builtin:walkway"}, "the works, and the footpath")
	_expect(ToDo.cut_off_row({"count": 4, "at": Vector3.ZERO}).is_empty() and not ToDo.cut_off_row({"count": 5, "at": Vector3.ZERO}).is_empty(), "from five people on")
	_expect(ToDo.jobs_row({"jobs": 4}).is_empty(), "a few jobs are no reason to call")
	for kind in ToDo.KINDS:
		_expect(CityPhone.FROM.has(kind) and CityPhone.ICONS.has(kind) and CityPhone.TINTS.has(kind) and CityPhone.MUTES.has(kind), "%s has a sender, an icon, a colour and a name to mute" % kind)
	phone.view = CityPhone.View.TO_DO
	phone._first = 0
	var shown := func() -> Array:
		return phone._targets().filter(func(target: Array) -> bool: return target[1] == "row").map(func(target: Array) -> String: return target[2]["kind"])
	_expect(shown.call() == ["dead", "jam", "stranded", "closing"], "as many as fit: %s" % [shown.call()])
	for i in 20:
		var wheel := InputEventMouseButton.new()
		wheel.button_index = MOUSE_BUTTON_WHEEL_DOWN
		wheel.pressed = true
		wheel.position = phone._corner() + phone.PHONE * 0.5
		phone._gui_input(wheel)
	_expect(shown.call() == ["school", "jobs", "lots", "shops"], "the wheel brings the rest: %s" % [shown.call()])
	for target: Array in phone._targets():
		_expect(target[1] in ["tab", "bell"] or target[0].end.y <= phone._tab_box(0).position.y, "nothing lies on the tabs")
	_click(phone, "row", row_of.call("school"))
	_click(phone, "mute")
	_expect(phone.is_muted("school") and not phone.is_muted("jam"), "one kind is muted alone")
	_expect(phone._rows().back()["kind"] == "school" and phone._rows().size() == phone.to_do.rows.size() and phone._chosen == "", "it closes and stands last")
	_expect(phone._told == PackedStringArray(["School places muted", "Won't ring"]), "and the phone says so: %s" % [phone._told])
	phone._mute("lots", true)
	_expect(phone._told[1] == "Moved to the bottom", "a wish never rang")
	phone._mute("lots", false)
	phone._ring = Ring.new()
	phone.close()
	phone._peeked = ""
	city.jam = {"junctions": PackedInt32Array(), "positions": PackedVector3Array()}
	city.stranded = {"positions": PackedVector3Array(), "stranded": 0, "waiting_for_home": 0}
	city.dead = []
	city.streets = []
	city.no_grave = 0
	city.not_fetched = 0
	city.no_bed = 0
	city.no_ambulance = 0
	city.jobs = 0
	city.calls = {"closing": {}, "loss": {}, "shop": city.calls["shop"], "cut_off": {}}
	phone.to_do.ask()
	_expect(phone._peeked == "" and _kinds(phone) == ["school", "lots", "shops"], "neither it nor a wish rings, and the rows stay")
	phone.open()
	_click(phone, "row", phone.to_do.rows[0])
	_click(phone, "mute")
	_expect(not phone.is_muted("school") and phone._rows() == phone.to_do.rows, "and back")
	city.children = 0
	city.calls = {"closing": {}, "loss": {}, "shop": {}, "cut_off": {}}
	phone.to_do.ask()


func _run() -> void:
	_test_ring()
	root.size = Vector2i(1920, 1080)
	var city := City.new()
	root.add_child(city)
	var menu := Control.new()
	menu.position = Vector2(400.0, 700.0)
	menu.size = Vector2(1000.0, 380.0)
	root.add_child(menu)
	var phone := CityPhone.new()
	phone.to_do.simulation_node = city
	phone.keep_clear = [menu]
	root.add_child(phone)
	await process_frame

	phone.to_do.ask()
	_expect(phone.to_do.rows.is_empty(), "nothing to do in a quiet city")
	var home := {"id": 7, "stop": Vector3(10.0, 0.0, 20.0)}
	city.dead = [{"home": home, "home_key": 7}, {"home": home, "home_key": 8}]
	city.streets = [{"at": Vector3(5.0, 0.0, 5.0), "buildings": 12, "days": 6}, {"at": Vector3.ZERO, "buildings": 2, "days": 2},
		{"at": Vector3.ZERO, "buildings": 9, "days": 1}]
	city.no_grave = 2
	city.figures = {"housing_needed": 31, "free_lots": 0}
	phone.to_do.ask()
	_expect(_kinds(phone) == ["dead", "bins", "graves", "lots"], "every kind once, in order: %s" % [_kinds(phone)])
	_expect(phone.to_do.rows[0]["title"].ends_with(" has died"), "the first by name")
	_expect(phone.to_do.rows[0]["detail"] == "2 waiting to be fetched", "and how many")
	_expect(phone.to_do.rows[1]["detail"] == "14 buildings, up to 6 days", "bins as the signs count them")
	_expect(phone.to_do.rows[3]["detail"] == "31 homes wanted", "the homes Rust finds missing")
	city.is_busy = true
	city.no_grave = 0
	phone.to_do.ask()
	_expect(_kinds(phone) == ["dead", "bins", "lots"], "no answer is not nothing")
	city.is_busy = false

	_expect(not phone._has_point(Vector2(100.0, 1000.0)), "no phone, no clicks taken")
	_expect(phone.fits(), "a menu beside it is not in its way")
	phone.open()
	for i in 90:
		phone._process(1.0 / 30.0)
	_expect(phone._has_point(Vector2(100.0, 900.0)) and not phone._has_point(Vector2(1000.0, 900.0)), "it takes only its own clicks")
	var places: Array[Vector3] = []
	phone.place_chosen.connect(func(at: Vector3) -> void: places.append(at))
	_click(phone, "row", phone.to_do.rows[0])
	_click(phone, "row", phone.to_do.rows[2])
	_expect(places == [home["stop"]], "the camera goes to a row's place, if it has one")
	_click(phone, "tab", CityPhone.View.CITY)
	phone.set_growth(city.get_growth_overview())
	_expect(phone.zone_line(CityPhone.ZONES[0], phone._zones["residential"]) == "31 wanted", "a zone's row tells its need")
	_expect(phone.zone_line(CityPhone.ZONES[1], {"figures": {"shops_needed": 1200, "free_lots": 1}}) == "1,200 needed, 1 free lot", "and its room")
	_click(phone, "zone", CityPhone.ZONES[0])
	phone._process(0.0)
	_expect(phone.view == CityPhone.View.ZONE and phone._scroll.visible, "a zone's page")
	_click(phone, "back")
	_expect(phone.view == CityPhone.View.CITY, "its arrow leads back")
	_click(phone, "zone", CityPhone.ZONES[1])
	_click(phone, "tab", CityPhone.View.CITY)
	phone._process(0.0)
	_expect(not phone._scroll.visible, "and back")

	_test_warnings(phone, city)

	menu.position = Vector2(100.0, 900.0)
	menu.size = Vector2(1700.0, 180.0)
	phone._process(0.1)
	_expect(phone.is_open and phone._corner().y + phone.PHONE.y * phone.UIStyle.ui_scale() < 900.0, "it stands on a low menu")
	menu.position.y = 300.0
	phone._process(0.1)
	_expect(not phone.is_open and not phone.fits(), "and makes way for a tall one")
	await _test_bell(city)
	print("City phone tests: %d failures" % _failed)
	quit(0 if _failed == 0 else 1)
