# SPDX-License-Identifier: GPL-3.0-or-later

## Checks economy money/quantity displays, what a cemetery and a school show and warn of, the education page, and the asset editor's economy profile selector.
## Editor controllers stay detached so this test never changes user configuration.
extends SceneTree

const EconomyOverview = preload("res://scripts/ui/economy_overview.gd")
const BuildingInspector = preload("res://scripts/ui/building_inspector.gd")
const BurialNotice = preload("res://scripts/ui/burial_notice.gd")
const SchoolingNotice = preload("res://scripts/ui/schooling_notice.gd")

var _failures := 0

func _initialize() -> void:
	call_deferred("_run")

func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures += 1
		push_error(message)

func _label_texts(root_control: Node) -> Array[String]:
	var texts: Array[String] = []
	for child in root_control.find_children("*", "Label", true, false):
		texts.append((child as Label).text)
	return texts

# The two daily warnings, each shown while its number is not 0, from the bridge's own keys.
func _check_burial_notice() -> void:
	var simulation := SimulationNode.new()
	root.add_child(simulation)
	var notice := BurialNotice.new()
	notice.simulation_node = simulation
	root.add_child(notice)
	await process_frame
	var none: Dictionary = simulation.get_burial_warnings()
	_expect(none == {"no_grave": 0, "not_fetched": 0}, "An empty city warns of nothing: %s" % none)
	notice.refresh()
	_expect(notice.texts().is_empty(), "No warning without dead: %s" % notice.texts())
	notice.show_warnings({"no_grave": 12, "not_fetched": 1})
	_expect(notice.texts() == PackedStringArray([
		"No free graves: 12 of yesterday's dead were buried outside the city. Build a churchyard.",
		"The hearses cannot keep up: 1 of the dead was not fetched in time yesterday and was buried outside the city.",
	]), "Both warnings show: %s" % notice.texts())
	notice.refresh()
	_expect(notice.texts().is_empty(), "A new day without them hides both: %s" % notice.texts())
	notice.queue_free()
	simulation.queue_free()
	await process_frame

# The two daily warnings about schooling and the education page, from the bridge's own keys.
func _check_schooling() -> void:
	var simulation := SimulationNode.new()
	root.add_child(simulation)
	var notice := SchoolingNotice.new()
	notice.simulation_node = simulation
	root.add_child(notice)
	await process_frame
	var none: Dictionary = simulation.get_schooling_warnings()
	_expect(none == {"children": 0, "jobs": 0}, "An empty city warns of no schooling: %s" % none)
	notice.show_warnings({"children": 22})
	_expect(notice.texts() == PackedStringArray([
		"22 children have no school place. Build a school.",
	]), "The schooling warning shows: %s" % notice.texts())
	var plate: Control = notice._notices[0]
	_expect(plate.row == 1, "It stands in the topmost free row: %d" % plate.row)
	notice.is_driving = func() -> bool: return true
	notice._process(60.0)
	_expect(not notice.visible, "Nothing blocks the view of a driver")
	notice.is_driving = func() -> bool: return false
	notice._process(1.0)
	_expect(notice.visible and notice.texts().size() == 1, "It waits until the drive is over")
	notice._process(notice.HOLD_S)
	_expect(notice.texts().is_empty(), "It goes by itself")
	notice.show_warnings({"children": 22})
	_expect(notice.texts().is_empty(), "The same number does not come back")
	notice.show_warnings({"children": 23})
	notice.refresh()
	_expect(notice.texts().is_empty(), "A new day without them hides both: %s" % notice.texts())
	var overview := EconomyOverview.new()
	var page: Control = overview._build_education_tab()
	var figures: Dictionary = simulation.get_education_overview()
	var asked := {"school_places": 150, "pupils": 149, "school_age": 171, "university_places": 520,
		"students": 59, "university_refused": 2, "adults": PackedInt64Array([1291, 68, 551]),
		"open_jobs": PackedInt64Array([12, 5, 3]), "jobless": PackedInt64Array([31, 4, 1])}
	_expect(figures.keys() == asked.keys(), "The page reads the bridge's keys: %s" % [figures.keys()])
	overview._show_education(figures)
	overview._show_education(asked)
	var shown := _label_texts(page)
	for text in ["150", "149", "171", "520", "59", "2", "1,910", "1,291", "68", "551", "20", "12", "5", "3", "36", "31", "4", "1", "No schooling", "Secondary", "University"]:
		_expect(shown.has(text), "The education page shows %s: %s" % [text, shown])
	page.free()
	overview.free()
	notice.queue_free()
	simulation.queue_free()
	await process_frame

# The food aid slider among the policies: its words and the budget line its impact names.
func _check_food_aid(overview: EconomyOverview) -> void:
	var simulation := SimulationNode.new()
	var texts: Array = []
	for days in [3.0, 1.0, 0.0]:
		_expect(simulation.set_economy_policy_value("food_aid_days", days), "The slider sets %s" % days)
		for control: Dictionary in simulation.get_economy_overview()["fiscal_policy_controls"]:
			if control["id"] == "food_aid_days":
				texts.append(overview._policy_value_text(control["value"], control["unit"]))
				_expect([control["group"], control["impact_field"], control["impact_label"], control["max"]]
					== ["Transfers", "food_aid", "Food Aid", 7.0], "The food aid control: %s" % control)
	_expect(texts == ["3 days", "1 day", "Closed"], "The slider's words: %s" % [texts])
	simulation.free()

func _run() -> void:
	var overview := EconomyOverview.new()
	_expect(overview._expense_money(100.0) == "-$100", "Input purchases display as expenses")
	_expect(overview._expense_money(-100.0) == "+$100", "Input refunds display as returned money")
	_expect(overview._electricity_energy(500.0) == "500.0 kWh", "Electricity displays kWh")
	_expect(overview._electricity_energy(1500.0) == "1.5 MWh", "Large electricity totals display MWh")
	_check_food_aid(overview)
	var population: Control = overview._build_population_tab()
	overview._show_population({"children": 25, "adults": 50, "elders": 25, "mean_age": 41.2,
		"born": 1, "died": 1250, "buried_in_city": 1180, "buried_outside": 70, "arrived": 3, "departed": 4, "came_of_age": 5, "retired": 6,
		"households": 2389, "on_food_aid": 43})
	var shown := _label_texts(population)
	for text in ["25  25%", "50  50%", "41.2", "Born", "1", "Deaths yesterday", "1,250 (in the city 1,180, outside 70)", "Arrived", "3", "Departed", "4", "Came of age", "5", "Retired", "6", "On food aid", "43 households (1.8%)"]:
		_expect(shown.has(text), "The population page shows %s: %s" % [text, shown])
	population.free()
	var bridge := SimulationNode.new()
	_expect(bridge.get_population_overview().has_all(["households", "on_food_aid"]), "The page reads the bridge's keys")
	bridge.free()
	overview.free()
	var inspector := BuildingInspector.new()
	_expect(inspector._quantity(750.0, "kg") == "750 kg", "Small deposits display kilograms")
	_expect(inspector._quantity(20000.0, "kg") == "20 t", "Large deposits convert kilograms to tonnes")
	_expect(inspector._electricity_quantity(1500.0, "kW", "MW") == "1.5 MW", "Capacity displays power rather than energy")
	var window := Window.new()
	var title := Label.new()
	var body := VBoxContainer.new()
	inspector._populate({"window": window, "title_label": title, "stats_body": body}, {
		"zone_type": "residential", "household_stock_total": 12.0,
		"electricity_consumption_kwh": 1500.0, "electricity_local_kwh": 1000.0,
		"electricity_imported_kwh": 500.0, "electricity_cost": 325.0,
		"household_count": 3, "household_ages": [PackedInt32Array([44, 41, 9]), PackedInt32Array([70])],
		"inventory": [{"name": "packaged_food", "unit": "kg", "amount": 100.0, "daily_input_units": 200.0}],
	})
	var labels: Array[String] = []
	for child in body.find_children("*", "Label", true, false):
		labels.append((child as Label).text)
	# Where the power came from and what it cost are the Power cell's tooltip.
	var tooltips := ""
	for child in body.find_children("*", "Control", true, false):
		tooltips += (child as Control).tooltip_text + "\n"
	_expect(labels.has("12 kg"), "Household supplies display kilograms")
	_expect(labels.has("1.5 MWh") and "1 MWh local, 500 kWh imported" in tooltips, "Building consumption, local supply and imports carry energy units")
	_expect("$325" in tooltips, "Building electricity cost remains money")
	_expect(labels.has("100 kg") and "Uses 200 kg a day" in tooltips, "Stock and recipe rate carry their resource unit")
	# A home's members by age are its Residents row's tooltip.
	_expect("44, 41, 9\n70\nand 1 more" in tooltips, "A home lists its households' ages: %s" % tooltips)
	# A cemetery shows its graves and hearses and nothing of a business's.
	inspector._populate({"window": window, "title_label": title, "stats_body": body}, {
		"zone_type": "utility", "business_summary": true, "business_status": "Running",
		"worker_count": 5, "worker_capacity": 5, "graves": 390, "graves_used": 312,
		"buried_yesterday": 14, "graves_free_tomorrow": 13,
		"hearses": 2, "hearses_out": 1, "bodies_waiting": 2, "electricity_cost": 3.0,
	})
	labels = _label_texts(body)
	for text in ["312", "of 390", "14", "13", "1 of 2", "2", "5 of 5"]:
		_expect(labels.has(text), "A cemetery shows %s: %s" % [text, labels])
	for text in ["Output", "Today", "Yesterday", "In the bank"]:
		_expect(not labels.has(text), "A cemetery has no %s: %s" % [text, labels])
	_expect(inspector._subtitle({"graves": 390}) == "Cemetery", "A cemetery is called one")
	# A school shows its pupils, staff by level and wages, and nothing of a business's.
	var school := {
		"zone_type": "utility", "business_summary": true, "business_status": "Too few staff",
		"worker_count": 4, "worker_capacity": 15, "business_active_worker_capacity": 14,
		"school_places": 150, "pupils": 132, "is_university": false, "school_understaffed": true,
		"daily_wages": 612.0, "electricity_cost": 3.0,
		"job_levels": PackedInt32Array([0, 6, 7]), "job_levels_filled": PackedInt32Array([0, 3, 1]),
	}
	inspector._populate({"window": window, "title_label": title, "stats_body": body}, school)
	labels = _label_texts(body)
	for text in ["Pupils", "132", "of 150 places", "$612", "University jobs", "1 of 7", "School jobs", "3 of 6", "Too few staff: today does not count"]:
		_expect(labels.has(text), "A school shows %s: %s" % [text, labels])
	for text in ["Output", "Today", "Yesterday", "Other jobs"]:
		_expect(not labels.has(text), "A school has no %s: %s" % [text, labels])
	_expect(inspector._subtitle(school) == "School", "A school is called one")
	inspector._populate({"window": window, "title_label": title, "stats_body": body}, school.merged({"is_university": true, "school_understaffed": false}, true))
	labels = _label_texts(body)
	_expect(labels.has("Students") and not labels.has("Too few staff: today does not count"), "A staffed university shows its students: %s" % [labels])
	body.free()
	title.free()
	window.free()
	inspector.free()
	await _check_burial_notice()
	await _check_schooling()
	var authoring := AssetAuthoringPolicy.new()
	_expect(authoring.reload_catalog().is_empty(), "Authoring catalog loads")
	var metadata := {"asset_class": "building", "placement_mode": "zoned_private", "zone_type": "industrial", "economy_profile": "machinery_factory_basic"}
	var descriptor: Dictionary = JSON.parse_string(authoring.inspect_json(JSON.stringify(metadata)))["descriptor"]
	_expect(descriptor["profiles"].any(func(profile): return profile["id"] == "machinery_factory_basic"), "Asset editor offers the new processor profile")
	_expect(descriptor["selected_profile"]["profile"]["worker_capacity"] == 16 and not descriptor["fields"].has("worker_capacity"), "Machinery profile owns sixteen read-only jobs")
	if _failures == 0:
		print("economy_machinery_test: PASS")
	quit(0 if _failures == 0 else 1)
