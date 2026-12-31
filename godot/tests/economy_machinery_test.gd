# SPDX-License-Identifier: GPL-3.0-or-later

## Checks economy money/quantity displays, the economy window's pages and chart, what a cemetery and a school show, and the asset editor's economy profile selector.
## Editor controllers stay detached so this test never changes user configuration.
extends SceneTree

const EconomyOverview = preload("res://scripts/ui/economy_overview.gd")
const BuildingInspector = preload("res://scripts/ui/building_inspector.gd")
const DayChart = preload("res://scripts/ui/economy/day_chart.gd")
const Sheet = preload("res://scripts/ui/economy/sheet.gd")
const PolicyPage = preload("res://scripts/ui/economy/policy_page.gd")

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

# Closed days: `count` of them, the first the day 5.
func _history(count: int) -> Array:
	var days := []
	for i in count:
		days.append({"day_index": 5 + i, "treasury": -2500.0, "income": 1000.0, "expenses": 1500.0, "net": -500.0,
			"tax_income": 900.0, "income_tax": 400.0, "household_vat": 300.0, "property_tax": 150.0, "business_profit_tax": 50.0,
			"utility_service_revenue": 80.0, "hospital_fees": 20.0, "construction_service_costs": 200.0, "city_wages": 900.0, "benefits": 447.0,
			"pensions": 300.0, "child_support": 100.0, "unemployment_benefits": 40.0, "food_aid": 7.0, "fuel_input_purchases": -40.0, "imports_owa": 0.0,
			"power_produced": 80.0, "power_consumed": 60.0, "power_unmet": 40.0, "coal_consumed": 12.0, "coal_inventory": 700.0 + i,
			"electricity_revenue": 90.0, "electricity_fuel_cost": 30.0, "electricity_wage_cost": 20.0, "electricity_net": 30.0})
	return days

func _expect_texts(page: Node, texts: Array, what: String) -> void:
	var shown := _label_texts(page)
	for text: String in texts:
		_expect(shown.has(text), "%s shows %s: %s" % [what, text, shown])

# The economy window over an empty world, then its pages with figures by the bridge's own keys.
func _check_economy() -> void:
	var simulation := SimulationNode.new()
	root.add_child(simulation)
	var window := EconomyOverview.new()
	window.simulation_node = simulation
	root.add_child(window)
	for page: String in EconomyOverview.PAGES:
		window.show_page(page)
		await process_frame
		_expect(window._pages[page].visible and window.size.y > 150, "%s opens in an empty city: %s" % [page, window.size])
	var overview: Dictionary = simulation.get_economy_overview()
	_expect((overview.get("history", []) as Array).is_empty(), "No day is closed yet")
	_expect(not window._pages["Budget"]._chart_band.visible, "No chart without a closed day")
	var month := _history(12)
	overview["history"] = month
	overview["treasury"] = -2500.4
	var budget: Control = window._pages["Budget"]
	budget.fill(overview, month.slice(-7))
	_expect_texts(budget, ["−$2,500", "−$3,500", "Net in 7 days", "$7,000", "$10,500", "$6,300", "$2,800", "$1,400", "+$280", "Food aid", "$49", "Hospital fees", "$140"], "The budget")
	_expect(budget._expenses.get_child(0) == budget._blocks["city_wages"], "The largest expense comes first")
	_expect(budget._bars["fuel_input_purchases"].parts[0][0] == 0.0, "Money paid back has no bar")
	_expect(is_equal_approx(budget._bars["city_wages"].parts[0][0], 1.0), "The largest fills its bar")
	budget.fill(overview, month.slice(-1))
	_expect_texts(budget, ["−$500", "Net", "$1,000", "+$40"], "A day's budget")
	var services: Control = window._pages["Services"]
	services.fill(overview, month.slice(-7))
	_expect_texts(services, ["60%", "700 kWh", "560 kWh", "84 kg", "711 kg", "+$210", "−$210", "−$140", "−$70", "+$630"], "Services")
	services.fill(overview, [])
	_expect(not services._own[0].is_visible_in_tree(), "No share of no electricity")
	var policy: Control = window._pages["Policy"]
	policy.fill(overview, month.slice(-7))
	_expect_texts(policy, ["Property tax, homes", "Paid for at most", "+$400", "−$300", "Food aid", "−$7", "3 days", "Benefits and fees", "Hospital fee", "Free", "+$20", "$2,800 collected"], "Policy")
	policy._choose("unemployment_max_days")
	_expect_texts(policy, ["Unemployment benefit", "$280 paid"], "A policy without a sum of its own")
	_expect(policy._rows["unemployment_max_days"]["sum"].text == "", "and none stands in its row")
	_expect(PolicyPage.value_text(0.2, "percent") == "20%" and PolicyPage.value_text(1.5, "multiplier") == "×1.50" and PolicyPage.value_text(1.0, "days") == "1 day", "Values carry their unit")
	var slider: HSlider = policy._rows["income_tax"]["slider"]
	slider.set_meta(&"held", true)
	slider.set_value_no_signal(0.33)
	policy.fill(overview, month.slice(-7))
	_expect(is_equal_approx(slider.value, 0.33), "A held slider keeps the player's value")
	slider.remove_meta(&"held")
	slider.value = 0.25
	await create_timer(0.2).timeout
	for control: Dictionary in simulation.get_economy_overview()["fiscal_policy_controls"]:
		if control["id"] == "income_tax":
			_expect(is_equal_approx(control["value"], 0.25), "The slider sets the tax: %s" % control["value"])
	_check_food_aid(simulation)
	_check_hospital_fee(simulation)
	var population: Control = window._pages["Population"]
	population.fill({"children": 25, "adults": 1050, "elders": 25, "mean_age": 41.2, "born": 1, "died": 1250,
		"fell_ill": 1310, "recovered": 1290, "died_without_care": 37, "buried_in_city": 1180, "buried_outside": 70, "arrived": 3, "departed": 4, "came_of_age": 5, "retired": 6,
		"households": 2389, "on_food_aid": 43, "happiness": 57, "unhappy_percent": 8, "left_in_ten_days": 1200})
	_expect_texts(population, ["1,100", "41", "25", "1,050", "95%", "+1", "−1,250", "Fell ill", "1,310", "Recovered", "1,290", "Died without care", "37", "1,180", "70", "+3", "−4", "5", "6", "−1,250", "On food aid", "43 households (1.8%)",
		"57", "Happiness", "8%", "Unhappy families", "1,200", "Left in 10 days"], "Population")
	var nobody: Dictionary = simulation.get_population_overview()
	_expect(nobody.has_all(["fell_ill", "recovered", "died_without_care", "households", "on_food_aid", "happiness", "unhappy_percent", "left_in_ten_days"]), "The page reads the bridge's keys")
	population.fill(nobody)
	_expect(population._happiness.values().all(func(figure: Label) -> bool: return figure.text == "–"), "A city without families has no happiness, not 0")
	var education: Control = window._pages["Education"]
	var figures: Dictionary = simulation.get_education_overview()
	var asked := {"school_places": 150, "pupils": 149, "school_age": 171, "university_places": 520,
		"students": 59, "university_refused": 2, "adults": PackedInt64Array([1291, 68, 551]),
		"open_jobs": PackedInt64Array([12, 5, 3]), "jobless": PackedInt64Array([31, 4, 0]), "unfillable_jobs": PackedInt64Array([0, 1, 3])}
	_expect(figures.keys() == asked.keys(), "The page reads the bridge's keys: %s" % [figures.keys()])
	education.fill(asked, 36)
	_expect_texts(education, ["149 of 150 places", "59 of 520 places", "171", "2", "1,910", "1,291", "68", "551", "20", "12", "5", "3", "35", "31", "4", "0",
		"None", "Secondary", "University", "36 children have no school place"], "Education")
	var marked: Array = education._cells["open_jobs"].map(func(cell: Label) -> bool: return cell.theme_type_variation == &"WarnValue")
	_expect(marked == [false, true, true, false], "The jobs nobody can take stand out: %s" % [marked])
	education.fill(asked, 0)
	_expect(not education._warning_band.visible, "No band without a child left out")
	_expect(simulation.get_burial_warnings() == {"no_grave": 0, "not_fetched": 0} and simulation.get_schooling_warnings() == {"children": 0, "jobs": 0}
		and simulation.get_care_warnings() == {"no_bed": 0, "no_ambulance": 0}, "An empty city warns of nothing")
	window.queue_free()
	simulation.queue_free()
	await process_frame

# The food aid slider among the policies: its words and the budget line its impact names.
func _check_food_aid(simulation: SimulationNode) -> void:
	var texts: Array = []
	for days in [3.0, 1.0, 0.0]:
		_expect(simulation.set_economy_policy_value("food_aid_days", days), "The slider sets %s" % days)
		for control: Dictionary in simulation.get_economy_overview()["fiscal_policy_controls"]:
			if control["id"] == "food_aid_days":
				texts.append(PolicyPage.value_text(control["value"], control["unit"]))
				_expect([control["group"], control["impact_field"], control["impact_label"], control["max"]]
					== ["Transfers", "food_aid", "Food Aid", 7.0], "The food aid control: %s" % control)
	_expect(texts == ["3 days", "1 day", "Closed"], "The slider's words: %s" % [texts])

# The hospital fee among the policies: free at 0, its steps and the budget line its impact names.
func _check_hospital_fee(simulation: SimulationNode) -> void:
	var texts: Array = []
	for fee in [144.0, 900.0, 0.0]:
		_expect(simulation.set_economy_policy_value("hospital_fee", fee), "The slider sets %s" % fee)
		for control: Dictionary in simulation.get_economy_overview()["fiscal_policy_controls"]:
			if control["id"] == "hospital_fee":
				texts.append(PolicyPage.value_text(control["value"], control["unit"]))
				_expect([control["group"], control["impact_field"], control["impact_kind"], control["max"], control["step"]]
					== ["Fees", "hospital_fees", "revenue", 300.0, 10.0], "The hospital fee control: %s" % control)
	_expect(texts == ["$140", "$300", "Free"], "The slider's words: %s" % [texts])

func _check_chart() -> void:
	_expect(DayChart.round_up(0.0) == 0.0 and DayChart.round_up(41000.0) == 50000.0 and is_equal_approx(DayChart.round_up(1190.0), 1200.0), "An axis ends on a round number")
	var chart := DayChart.new(150.0)
	var none := func(_day: int) -> Array: return []
	chart.show_columns(PackedInt64Array([1, 2]), [["text", PackedFloat64Array([900.0, 0.0])]], [["bad", PackedFloat64Array([1400.0, -50.0])]], Sheet.short_money, none)
	_expect(chart.ticks() == PackedFloat64Array([1000.0, 0.0, -1500.0]), "Up and down from zero: %s" % [chart.ticks()])
	chart.show_columns(PackedInt64Array([1]), [["a", PackedFloat64Array([30.0])], ["b", PackedFloat64Array([15.0])]], [], Sheet.short_energy, none)
	_expect(chart.ticks() == PackedFloat64Array([50.0, 25.0, 0.0]), "A stack is as high as its parts: %s" % [chart.ticks()])
	chart.show_columns(PackedInt64Array([1]), [["a", PackedFloat64Array([0.0])]], [], Sheet.short_energy, none)
	_expect(chart.ticks() == PackedFloat64Array([1.0, 0.0]), "Nothing still has an axis: %s" % [chart.ticks()])
	chart.show_line(PackedInt64Array([1, 2]), PackedFloat64Array([5.0, 5.0]), Sheet.short_money, none)
	var flat := chart.ticks()
	_expect(flat[0] > flat[1] and flat[0] >= 5.0 and flat[1] <= 5.0, "A flat line has an axis: %s" % [flat])
	_expect(Sheet.short_money(-25000.0) == "−$25k" and Sheet.short_money(1500.0) == "$1.5k" and Sheet.short_energy(6000.0) == "6 MWh", "Short forms stand on axes")
	chart.free()

func _run() -> void:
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
	# A hospital shows its patients, ambulances, staff and wages. Without a patient it has no job.
	var hospital := {
		"zone_type": "utility", "business_summary": true, "business_status": "Too few staff",
		"worker_count": 12, "worker_capacity": 60, "business_active_worker_capacity": 41,
		"hospital_beds": 60, "patients": 41, "hospital_state": "too_few_staff",
		"ambulances": 4, "ambulances_out": 2, "ambulances_waited_for": 3, "daily_wages": 5330.0,
	}
	inspector._populate({"window": window, "title_label": title, "stats_body": body}, hospital)
	labels = _label_texts(body)
	for text in ["Patients", "41", "of 60 beds", "2 of 4 out, 3 waiting", "12 of 41", "$5,330", "Too few staff: nobody is healed today"]:
		_expect(labels.has(text), "A hospital shows %s: %s" % [text, labels])
	for text in ["Output", "Today", "Yesterday", "In the bank", "No patients"]:
		_expect(not labels.has(text), "A hospital has no %s: %s" % [text, labels])
	_expect(inspector._subtitle(hospital) == "Hospital", "A hospital is called one")
	inspector._populate({"window": window, "title_label": title, "stats_body": body}, hospital.merged({
		"business_status": "No patients", "hospital_state": "no_patients", "patients": 0, "worker_count": 0,
		"business_active_worker_capacity": 0, "ambulances_out": 0, "ambulances_waited_for": 0}, true))
	labels = _label_texts(body)
	_expect(labels.has("No patients") and labels.has("0 of 4 out") and not labels.has("Too few staff: nobody is healed today"), "An empty hospital says so: %s" % [labels])
	body.free()
	title.free()
	window.free()
	inspector.free()
	_check_chart()
	await _check_economy()
	var authoring := AssetAuthoringPolicy.new()
	_expect(authoring.reload_catalog().is_empty(), "Authoring catalog loads")
	var metadata := {"asset_class": "building", "placement_mode": "zoned_private", "zone_type": "industrial", "economy_profile": "machinery_factory_basic"}
	var descriptor: Dictionary = JSON.parse_string(authoring.inspect_json(JSON.stringify(metadata)))["descriptor"]
	_expect(descriptor["profiles"].any(func(profile): return profile["id"] == "machinery_factory_basic"), "Asset editor offers the new processor profile")
	_expect(descriptor["selected_profile"]["profile"]["worker_capacity"] == 16 and not descriptor["fields"].has("worker_capacity"), "Machinery profile owns sixteen read-only jobs")
	if _failures == 0:
		print("economy_machinery_test: PASS")
	quit(0 if _failures == 0 else 1)
