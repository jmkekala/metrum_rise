# SPDX-License-Identifier: GPL-3.0-or-later

## The building inspector's card (`building_card.gd` filled by `building_inspector.gd`) from
## made-up infos in the shape of `get_building_info_at`: what each kind of building and state
## shows, which rows are marked, how many marks are drawn, the day and night sheets, and that the
## card opens at the size of its content, is dragged by its title and is closed by its button.
extends SceneTree

const Inspector = preload("res://scripts/ui/building_inspector.gd")
const Card = preload("res://scripts/ui/building_card.gd")
const SceneLighting = preload("res://scripts/core/scene_lighting.gd")

class SimulationStub extends Node:
	var info := {}
	var funding := -1.0
	func pick_building_at(x: float, z: float) -> Variant: return Vector2(x, z)
	func get_building_info_at(_x: float, _z: float) -> Dictionary: return info
	func get_current_minute_of_day() -> int: return 0
	func get_current_day() -> int: return 0
	func set_building_service_funding_override_at(_x: float, _z: float, _service: String, value: float) -> void:
		funding = value

class MenuStub extends Node:
	var open := true
	func is_overlay_open() -> bool: return open

var _failures := 0
var _inspector: Inspector
var _entry: Dictionary

func _initialize() -> void:
	call_deferred("_run")

func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures += 1
		push_error(message)

func _run() -> void:
	root.size = Vector2i(1600, 900)
	var scene := Node.new()
	root.add_child(scene)
	var sim := SimulationStub.new()
	sim.name = "SimulationNode"
	scene.add_child(sim)
	_inspector = Inspector.new()
	scene.add_child(_inspector)
	_entry = _inspector._create_window_entry("test")

	_test_home()
	_test_garbage()
	_test_flats()
	_test_food_aid()
	_test_business()
	_test_states()
	_test_sites()
	_test_plant(sim)
	_test_rejected_parking()
	_test_look()
	_inspector._open_windows.clear()
	await _test_window(sim)
	await _test_follows_building(sim)

	scene.free()
	SceneLighting.current_sun_elevation_deg = 90.0
	if _failures == 0:
		print("building_card_test: PASS")
	quit(0 if _failures == 0 else 1)

static func home(more := {}) -> Dictionary:
	return {"zone_type": "residential", "asset_display_name": "House 1", "level": 1,
		"adult_count": 1, "child_count": 1, "elder_count": 0, "household_count": 1, "household_capacity": 1,
		"household_stock_total": 2.7, "household_stock_days_avg": 1.4, "household_stock_days_min": 1.4,
		"household_replenishment_state": "Waiting for shopper", "household_replenishment_active": 1,
		"household_budget_avg": 340.0, "household_budget_total": 340.0, "household_power_arrears": 0.0,
		"electricity_consumption_kwh": 9.6, "electricity_local_kwh": 9.6, "electricity_imported_kwh": 0.0,
		"electricity_cost": 1.0, "parking_valid_places": 1, "worker_count": 0, "worker_capacity": 0,
		"inventory": []}.merged(more, true)

static func factory(more := {}) -> Dictionary:
	return {"zone_type": "industrial", "asset_display_name": "Food Processing Factory 1", "level": 1,
		"worker_count": 9, "worker_capacity": 10, "business_active_worker_capacity": 10,
		"business_summary": true, "business_status": "Running", "business_production_ratio": 0.9,
		"business_profit_today": 620.0, "business_profit_yesterday": 1180.0, "operating_budget": 12600.0,
		"electricity_consumption_kwh": 29.2, "electricity_local_kwh": 9.2, "electricity_imported_kwh": 20.0,
		"electricity_cost": 6.0, "parking_valid_places": 6, "dock_usable": 2, "dock_bays": 2,
		"inventory": [{"name": "grain", "unit": "kg", "amount": 60.0, "daily_input_units": 200.0},
			{"name": "machinery", "unit": "kg", "amount": 5.2, "daily_input_units": 2.0},
			{"name": "packaged_food", "unit": "kg", "amount": 380.0}]}.merged(more, true)

func _fill(info: Dictionary) -> void:
	_inspector._populate(_entry, info)

func _content() -> Control:
	return _entry["stats_body"]

# The text of every label of the card's content, top to bottom.
func _texts(under: Node = null) -> PackedStringArray:
	var texts: PackedStringArray = []
	for label: Label in (under if under != null else _content()).find_children("*", "Label", true, false):
		texts.append(label.text)
	return texts

# The label after `key`: rows, lines and cells all put the value right after its label.
func _value(key: String) -> String:
	var texts := _texts()
	var at := texts.find(key)
	return texts[at + 1] if at >= 0 and at + 1 < texts.size() else "<none>"

# The texts of the bands in `tone`.
func _toned(tone: Card.Tone) -> PackedStringArray:
	var texts: PackedStringArray = []
	for band in _content().get_children():
		if band.get_meta("tone", Card.Tone.PLAIN) == tone:
			texts.append(_texts(band)[0])
	return texts

# How many marks each row draws, top to bottom.
func _marks() -> Array:
	var counts := []
	for control in _content().find_children("*", "Control", true, false):
		if control is Card._Marks:
			counts.append(control.items.size())
	return counts

func _test_home() -> void:
	_fill(home())
	_expect((_entry["title_label"] as Label).text == "House 1" and _entry["parts"]["subtitle"].text == "Level 1", "The card names the building and its level")
	_expect(_value("Residents") == "2" and _value("Groceries") == "1.4 days" and _value("Money") == "$340", "A home shows its people, food and money: %s" % _texts())
	_expect(_texts().has("2.7 kg") and _value("Power") == "9.6 kWh" and _value("Parking") == "1", "A home shows its small facts")
	_expect(not _texts().has("Poorest household") and not _texts().has("Money per household"), "One household has no mean")
	_expect(_marks() == [2, 7], "A figure each and a week's shelf: %s" % [_marks()])
	_expect(_toned(Card.Tone.WARN) == PackedStringArray(["Groceries"]) and _texts().has("Waiting for shopper"), "Low food is marked with its reason")
	_expect(not _texts().has("Homes") and not _texts().has("Workers"), "A single home has no homes count and no workers")
	_fill(home({"household_stock_days_avg": 5.1, "household_replenishment_state": "Stable", "household_power_arrears": 12.0}))
	_expect(_toned(Card.Tone.WARN) == PackedStringArray(["Unpaid power bills"]) and _value("Unpaid power bills") == "$12", "Only the unpaid bill is marked")
	_fill(home({"household_stock_days_avg": 5.1, "household_replenishment_state": "Stable", "household_power_arrears": 0.4}))
	_expect(not _texts().has("Unpaid power bills"), "A debt that prints as $0 is not named")
	_fill(home({"household_stock_days_avg": 5.1, "household_replenishment_state": "Stable", "household_power_arrears": 0.6}))
	_expect(_value("Unpaid power bills") == "$1", "One that prints as $1 is")
	_expect(not _texts().has("Happiness"), "Without a score nothing is said of happiness")
	_fill(home({"happiness": 43, "happiness_direction": -1, "services_served": 4, "services_bought": 6,
		"happiness_causes": [["smoke", -25], ["services_near", 8], ["ill_without_care", -8], ["trip_long", -6], ["dirty_streets", -1]]}))
	_expect(_value("Happiness") == "43" and _texts().has("Falling"), "A home shows its happiness and where it goes: %s" % _texts())
	_expect(_value("Smoke") == "-25" and _value("Services near (4 of 6)") == "+8" and _value("Long trip to work") == "-6" and _value("Dirty streets") == "-1" and _value("Ill without care") == "-8", "And its causes: %s" % _texts())
	_expect(not _texts().has("Needs happiness 40 to improve"), "Nothing is said of a rise that happiness does not hold back")
	_fill(home({"happiness": 31, "happiness_direction": 0, "happiness_causes": [], "happiness_to_rise": 40}))
	_expect(_texts().has("Needs happiness 40 to improve"), "A home too unhappy to rise says so: %s" % _texts())
	_fill(home({"household_count": 12, "happiness": 57, "happiness_direction": 0, "happiness_causes": [["services_near", 5]]}))
	_expect(_value("Services near") == "+5" and not _texts().has("Rising"), "Of several households the means: %s" % _texts())

func _test_garbage() -> void:
	_fill(home())
	_expect(not _texts().has("Garbage"), "A building without bins says nothing of garbage")
	_fill(home({"household_stock_days_avg": 5.1, "garbage_bins": 2, "garbage_full": 1, "garbage_days": -1}))
	_expect(_value("Garbage") == "1 of 2 bins full" and _toned(Card.Tone.WARN).is_empty(), "A full bin is plain")
	_fill(home({"household_stock_days_avg": 5.1, "garbage_bins": 2, "garbage_full": 2, "garbage_days": 5}))
	_expect(_toned(Card.Tone.WARN) == PackedStringArray(["Garbage"]) and _texts().has("Not emptied for 5 days"), "Garbage beside the bins is marked")

	_fill(home({"household_stock_days_avg": 5.1, "garbage_bins": 2, "garbage_full": 0, "garbage_days": -1, "garbage_spilled": true}))
	_expect(_value("Garbage") == "Bin knocked over" and _toned(Card.Tone.WARN) == PackedStringArray(["Garbage"]), "A spill takes precedence")

func _test_flats() -> void:
	_fill(home({"adult_count": 38, "child_count": 16, "elder_count": 6, "household_count": 28, "household_capacity": 72,
		"household_stock_days_avg": 4.2, "household_stock_days_min": 1.1, "household_stock_total": 1492.0,
		"household_budget_total": 9520.0, "household_budget_min": 12.0,
		"household_replenishment_state": "Mixed", "household_replenishment_active": 3}))
	_expect(_marks() == [7], "No crowd of figures above twelve: %s" % [_marks()])
	_expect(_value("Residents") == "60" and _value("Adults") == "38" and _value("Homes") == "28 of 72", "Many residents are numbers: %s" % _texts())
	_expect(_texts().has("Lowest household 1.1 days\n3 homes restocking") and _texts().has("1.5 t"), "The worst off household is named")
	_expect(_value("Money per household") == "$340" and "$9,520" in _tooltip("Money per household"), "Several homes show their average")
	_expect(_value("Poorest household") == "$12" and _value("Supplies, average") == "4.2 days", "Means are called so, beside the poorest: %s" % _texts())
	_expect(not _texts().has("Money") and not _texts().has("Groceries"), "And nothing reads as one home's")

# A church's food aid with its hours and crew or the state in their place; a home's and a house of
# flats' own line; nothing where there is none.
func _test_food_aid() -> void:
	var church := {"zone_type": "utility", "worker_count": 5, "worker_capacity": 5, "graves": 390,
		"food_aid_state": "open", "food_aid_in_line": 14, "food_aid_on_way": 6, "food_aid_served_today": 52,
		"food_aid_churches": 1, "food_aid_open_minute": 600, "food_aid_close_minute": 975}
	_fill(church)
	_expect(_value("Food aid") == "In line: 14, on the way: 6", "A church shows its line: %s" % _texts())
	_expect(_texts().has("Served today: 52 households\nOpen 10:00 to 16:15, 5 of 5 workers"), "Its day, hours and crew: %s" % _texts())
	_fill(church.merged({"food_aid_churches": 2, "food_aid_served_today": 1}, true))
	_expect(_texts().has("Served today, all churches: 1 household\nOpen 10:00 to 16:15, 5 of 5 workers"), "Several churches share the day's count: %s" % _texts())
	for state: Array in [["closed_by_policy", "Closed by policy"], ["no_workers", "Closed: no workers"],
			["no_money", "Stopped: the city has no money"], ["no_food", "The shops have no food"]]:
		_fill(church.merged({"food_aid_state": state[0]}, true))
		_expect(_texts().has("Served today: 52 households\n%s" % state[1]) and _toned(Card.Tone.WARN).is_empty(), "%s replaces the hours: %s" % [state[1], _texts()])
	_fill({"zone_type": "utility", "worker_count": 5, "worker_capacity": 5, "graves": 390})
	_expect(not _texts().has("Food aid"), "A cemetery without the service says nothing of it")
	_fill(home({"households_on_food_aid": 1, "food_aid_last_day": 41}))
	_expect(_value("Food aid") == "Last on day 41", "A home shows its last basket: %s" % _texts())
	_fill(home({"households_on_food_aid": 1, "food_aid_last_day": -1}))
	_expect(_value("Food aid") == "First basket on the way", "Or that the first is coming: %s" % _texts())
	_fill(home({"household_count": 12, "household_capacity": 12, "households_on_food_aid": 3, "food_aid_last_day": 41}))
	_expect(_value("Food aid") == "3 of 12 households", "Flats show how many: %s" % _texts())
	_fill(home({"households_on_food_aid": 0, "food_aid_last_day": -1}))
	_expect(not _texts().has("Food aid"), "A home without it says nothing")

func _test_business() -> void:
	_fill(factory())
	_expect(_value("Workers") == "9 of 10" and _value("Output") == "90%", "Staffing and output: %s" % _texts())
	_expect(_marks() == [10, 1, 3], "Ten places, part of a day of grain, three days of machinery: %s" % [_marks()])
	_expect(_value("Grain") == "7 hours" and _value("Machinery") == "2.6 days" and _value("Packaged food") == "380 kg", "Inputs last, products weigh")
	_expect(_toned(Card.Tone.WARN) == PackedStringArray(["Grain"]), "Only the input about to run out is marked")
	_expect(_value("Today") == "+$620" and _value("Yesterday") == "+$1,180" and _value("In the bank") == "$12,600" and _value("Loading bays") == "2", "Money and site")
	_expect("20 kWh imported" in _tooltip("Power") and "$6" in _tooltip("Power"), "Power's cost and imports are in its tooltip")
	_fill(factory({"worker_count": 4, "worker_capacity": 15, "business_active_worker_capacity": 15, "business_profit_today": -140.0, "inventory": []}))
	_expect(_marks().is_empty() and _toned(Card.Tone.WARN) == PackedStringArray(["Workers"]), "Fifteen jobs are a number, marked when most are empty")
	_expect(_value("Today") == "−$140", "A loss carries its sign")
	_fill(factory({"worker_count": 8, "business_active_worker_capacity": 8, "business_status": "Demand-limited"}))
	_expect(_texts().has("8 of 10 jobs open, low demand"), "Closed jobs are explained")
	_fill(factory({"business_status": "Needs inputs", "inventory": [{"name": "coal", "unit": "kg", "amount": 30.0, "daily_input_units": 20.0}]}))
	_expect(_toned(Card.Tone.WARN) == PackedStringArray(["Coal"]), "The input holding the business up is marked")
	_fill(factory({"business_status": "Storage full", "budget_distress": true, "inventory": [{"name": "unheard_of", "unit": "kg", "amount": 0.0, "daily_input_units": 20.0}]}))
	_expect(_toned(Card.Tone.WARN) == PackedStringArray(["Out of money", "Storage full", "Unheard of"]) and _value("Unheard of") == "None", "Money, storage and an unknown good: %s" % _toned(Card.Tone.WARN))
	_expect(_marks() == [10, 1], "An empty stock keeps one faint mark")

func _test_states() -> void:
	_fill(home({"under_construction": true, "construction_remaining_hours": 14, "construction_progress": 0.62, "adult_count": 0, "child_count": 0, "household_count": 0}))
	_expect(_texts() == PackedStringArray(["Under construction", "14 hours left", "62%"]), "A site being built shows only that: %s" % _texts())
	var bare := {"worker_count": 0, "inventory": [{"name": "grain", "unit": "kg", "amount": 0.0, "daily_input_units": 200.0}]}
	_fill(factory(bare.merged({"broken": true, "business_status": "Asset broken"})))
	_expect(_toned(Card.Tone.BROKEN).size() == 1 and _toned(Card.Tone.WARN).is_empty() and not _texts().has("Workers"), "A broken building is red and nothing else is marked")
	_fill(factory(bare.merged({"is_deserted": true, "business_status": "Deserted"})))
	_expect(_toned(Card.Tone.WARN) == PackedStringArray(["Deserted"]) and _value("In the bank") == "$12,600", "A deserted building keeps its facts")
	_fill(home({"pending_redevelopment": true, "rezone_grace_days": 1, "household_stock_days_avg": 5.0}))
	_expect(_toned(Card.Tone.WARN) == PackedStringArray(["Rezoned, rebuilt in 1 day"]) and _texts().has("Residents"), "A rezoned home is still a home")

func _test_sites() -> void:
	_fill(factory({"zone_type": "utility", "asset_display_name": "Coal Mine 1", "extractor_resource": "coal", "extractor_has_site": true,
		"extractor_total_reserve_units": 20000.0, "extractor_available_reserve_units": 18400.0, "extractor_area_m2": 5200.0, "inventory": []}))
	_expect(_entry["parts"]["subtitle"].text == "Coal pit, level 1" and _value("Left in the pit") == "18.4 t" and _texts().has("of 20 t") and _value("Pit area") == "5,200 m²", "A pit shows its reserve: %s" % _texts())
	_fill(factory({"extractor_resource": "coal", "extractor_has_site": false}))
	_expect(_toned(Card.Tone.WARN).has("No pit"), "A mine without a pit says so")
	_fill(factory({"zone_type": "utility", "field_resource": "grain", "field_has_site": true, "field_area_m2": 12000.0,
		"adult_count": 2, "household_count": 1, "household_capacity": 1, "household_stock_days_avg": 4.0, "household_budget_avg": 125.0}))
	_expect(_value("Residents") == "2" and _value("Grain field") == "12,000 m²" and _value("Family money") == "$125", "A farm has a family and a field: %s" % _texts())
	_expect(_content().find_children("*", "Button", true, false).size() == 1, "A farm's field can be edited")

func _test_plant(sim: SimulationStub) -> void:
	_fill(factory({"zone_type": "utility", "asset_display_name": "Coal Power Plant", "utility_service": "power", "utility_service_available": true,
		"utility_power_production_today": 1200.0, "utility_power_consumed_today": 800.0, "power_staffed_capacity_kw": 1500.0,
		"service_funding_effective": 0.8, "utility_local_revenue": 90.0, "city_input_cost_today": 45.0}))
	_expect(_value("Workers") == "9" and _value("Used today") == "800 kWh" and _value("Produced") == "1.2 MWh" and _value("Staffed capacity") == "1.5 MW", "A plant shows what it makes: %s" % _texts())
	_expect(_value("Revenue") == "$90" and _value("City pays") == "$45" and _value("Funding") == "80%", "A plant shows its money")
	var slider: HSlider = _content().find_children("*", "HSlider", true, false)[0]
	slider.value = 0.5
	_expect(is_equal_approx(sim.funding, 0.5) and _value("Funding") == "50%", "The slider sets the plant's funding")

func _test_rejected_parking() -> void:
	_fill(home({"parking_rejected": PackedStringArray(["place 2: in the yard", "place 3: no way out"]),
		"dock_usable": 1, "dock_bays": 2, "dock_rejected": PackedStringArray(["bay 1: too short"])}))
	_expect(_value("Unusable parking places") == "2" and "no way out" in _tooltip("Unusable parking places"), "Rejected places are counted, with the reasons at hand")
	_expect(_value("Loading bays") == "1 of 2" and "too short" in _tooltip("Unusable loading bays"), "Rejected bays likewise")

func _test_look() -> void:
	for zone: String in ["residential", "commercial", "industrial", "utility", "office"]:
		for sun: float in [40.0, -5.0]:
			SceneLighting.current_sun_elevation_deg = sun
			_fill(home({"zone_type": zone}))
			var look := Card.look_for(zone, sun < 0.0)
			var style := (_entry["parts"]["sheet"] as PanelContainer).get_theme_stylebox("panel") as StyleBoxFlat
			_expect(style.bg_color == look["bg"], "The sheet is dark at night only")
			for part: String in ["text", "ink"]:
				_expect(_contrast(look[part], look["bg"]) >= 4.5, "%s %s must read on the sheet at sun %.0f" % [zone, part, sun])
	SceneLighting.current_sun_elevation_deg = 90.0

func _test_window(sim: SimulationStub) -> void:
	sim.info = factory({"center_x": 5.0, "center_z": 5.0})
	_expect(_inspector.try_inspect(Vector3(5, 0, 5), Vector2(300, 200)), "Clicking a building opens its card")
	var entry: Dictionary = _inspector._open_windows.values()[0]
	var window: Window = entry["window"]
	await process_frame
	await process_frame
	var needed: Vector2 = (entry["body"] as Control).get_combined_minimum_size()
	_expect(window.visible and window.size.y == int(needed.y) and window.size.x >= int(needed.x), "The window fits its content: %s, %s" % [window.size, needed])
	_expect(window.position.x > 300 and window.position.x < 400, "The card opens beside the cursor: %s" % window.position)
	var before := window.position
	var press := InputEventMouseButton.new()
	press.button_index = MOUSE_BUTTON_LEFT
	press.button_mask = MOUSE_BUTTON_MASK_LEFT
	press.pressed = true
	press.position = (entry["parts"]["title"] as Label).get_global_rect().get_center()
	window.push_input(press, true)
	var drag := InputEventMouseMotion.new()
	drag.button_mask = MOUSE_BUTTON_MASK_LEFT
	drag.position = press.position
	drag.relative = Vector2(25, 15)
	window.push_input(drag, true)
	_expect(window.position == before + Vector2i(25, 15), "The title drags the card: %s" % (window.position - before))
	sim.info = factory({"center_x": 5.0, "center_z": 5.0, "inventory": []})
	_inspector._refresh_open_windows()
	_expect(window.size.y < int(needed.y) and window.position == before + Vector2i(25, 15), "A refresh refits the card where it was dragged")
	(entry["parts"]["close"] as Button).pressed.emit()
	_expect(not _inspector.is_inspecting() and window.is_queued_for_deletion(), "× closes the card")

# The card moves with its building on the screen, hides under a menu and closes out of view.
func _test_follows_building(sim: SimulationStub) -> void:
	var camera := Camera3D.new()
	_inspector.add_child(camera)
	camera.look_at_from_position(Vector3(5, 60, 65), Vector3(5, 0, 5))
	camera.current = true
	sim.info = factory({"center_x": 5.0, "center_z": 5.0})
	_inspector.try_inspect(Vector3(5, 0, 5), Vector2(300, 200))
	var window: Window = _inspector._open_windows.values()[0]["window"]
	await process_frame
	await process_frame
	var building := Vector3(5, 0, 5)
	var beside := Vector2(window.position) - camera.unproject_position(building)
	camera.position.x += 6.0
	await process_frame
	await process_frame
	var moved := Vector2(window.position) - camera.unproject_position(building)
	_expect(moved.distance_to(beside) < 2.0, "The card keeps its place beside the building: %s, %s" % [beside, moved])
	var menu := MenuStub.new()
	menu.add_to_group(&"game_menu")
	_inspector.add_child(menu)
	await process_frame
	await process_frame
	_expect(not window.visible and _inspector.is_inspecting(), "A menu over the game hides the card")
	menu.open = false
	await process_frame
	await process_frame
	_expect(window.visible, "The card is back when the menu closes")
	camera.position.x += 500.0
	await process_frame
	await process_frame
	_expect(not _inspector.is_inspecting(), "The card closes when its building leaves the view")
	menu.free()
	camera.free()

# The tooltip of the row, line or cell that holds the label `key`.
func _tooltip(key: String) -> String:
	for label: Label in _content().find_children("*", "Label", true, false):
		if label.text != key:
			continue
		var at: Control = label
		while at != _content():
			if not at.tooltip_text.is_empty():
				return at.tooltip_text
			at = at.get_parent()
	return ""

static func _contrast(a: Color, b: Color) -> float:
	var la := a.srgb_to_linear().get_luminance()
	var lb := b.srgb_to_linear().get_luminance()
	return (maxf(la, lb) + 0.05) / (minf(la, lb) + 0.05)
