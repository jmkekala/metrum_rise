# SPDX-License-Identifier: GPL-3.0-or-later

## The city's phone: which rows there are and what they say, choosing one, the views, what it must
## not cover, and that it keeps what the simulation could not tell.
extends SceneTree

const CityPhone := preload("res://scripts/ui/city_phone.gd")
const ToDo := preload("res://scripts/ui/city_to_do.gd")

var _failed := 0


class City extends Node:
	var dead := []
	var streets := []
	var no_grave := 0
	var figures := {}
	var is_busy := false

	func get_waiting_dead(_near: Vector3, _most: int) -> Variant:
		return false if is_busy else {"has_cemetery": true, "dead": dead}

	func get_garbage_overview(_most: int) -> Variant:
		return false if is_busy else {"streets": streets}

	func get_burial_warnings() -> Dictionary:
		return {"no_grave": no_grave, "not_fetched": 0}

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


func _run() -> void:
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
	city.dead = [{"home": home}, {"home": home}]
	city.streets = [{"at": Vector3(5.0, 0.0, 5.0), "buildings": 12, "days": 6}, {"at": Vector3.ZERO, "buildings": 2, "days": 2},
		{"at": Vector3.ZERO, "buildings": 9, "days": 1}]
	city.no_grave = 2
	city.figures = {"housing_needed": 31, "free_lots": 0}
	phone.to_do.ask()
	_expect(_kinds(phone) == Array(ToDo.KINDS), "every kind once, in order: %s" % [_kinds(phone)])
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
	_expect(phone._figures == {"housing_needed": 31, "free_lots": 3}, "the figures of all zones")
	_click(phone, "growth")
	phone._process(0.0)
	_expect(phone.view == CityPhone.View.GROWTH and phone._scroll.visible, "the growth cards")
	_click(phone, "tab", CityPhone.View.CITY)
	phone._process(0.0)
	_expect(not phone._scroll.visible, "and back")

	menu.position = Vector2(100.0, 900.0)
	menu.size = Vector2(1700.0, 180.0)
	phone._process(0.1)
	_expect(phone.is_open and phone._corner().y + phone.PHONE.y * phone.UIStyle.ui_scale() < 900.0, "it stands on a low menu")
	menu.position.y = 300.0
	phone._process(0.1)
	_expect(not phone.is_open and not phone.fits(), "and makes way for a tall one")
	print("City phone tests: %d failures" % _failed)
	quit(0 if _failed == 0 else 1)
