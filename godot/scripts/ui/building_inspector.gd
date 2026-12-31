# SPDX-License-Identifier: GPL-3.0-or-later

## Building inspector: one card per inspected building, on the sheet of `building_card.gd`
## (borderless, dragged by its title, × or Esc closes).
##
## Call try_inspect() with a world position to populate and show a per-building
## window. Only one inspector is open at a time: inspecting another building
## replaces it, and inspecting the same building again closes it. The open window
## refreshes only when the in-game hour changes, so the steady-state cost is O(1)
## per frame. The window never keeps the keyboard, so the camera can move while it is open.
##
## Layout, top to bottom: the name and level in the zone's colour; what is wrong with the whole
## building (missing pack, deserted, rezoned, being built, out of money, full storage); then what
## can be counted, as marks: residents or workers, and each stock by the days it lasts; a farm's
## field, a pit's reserve or a plant's output; last the small facts (money, power, parking,
## loading bays). A row that needs the player is yellow. A fact the info does not carry is left
## out, and the rarer figures (power cost and imports, rejected parking places) are tooltips.
##
## The card stays beside its building while the camera moves, and closes when the building leaves
## the view. A menu over the game hides it.
##
## The inspected building and its land keep their light while all around them darkens
## (`land_light.gd`), until its card closes.
extends Node

const UIStyle = preload("res://scripts/ui/ui_style.gd")
const Card = preload("res://scripts/ui/building_card.gd")
const LandLight = preload("res://scripts/renderers/land_light.gd")
const SceneLighting = preload("res://scripts/core/scene_lighting.gd")

## The window's width at UI scale 1, the shadow's margin included; the height follows the content.
const CARD_WIDTH := Card.SHEET_WIDTH + 2 * Card.SHADOW_PAD
## The sun's height below which the card is dark: where the street lamps come on.
const NIGHT_SUN_DEG := 2.0
## A home's food is low below this many days, a business's input below one.
const HOME_LOW_DAYS := 2.0
const INPUT_LOW_DAYS := 1.0

@onready var simulation_node = $"../SimulationNode"

var _open_windows: Dictionary = {}
var _last_observed_hour: int = -1
var _land_light := LandLight.new()

func _ready() -> void:
	add_child(_land_light)
	# After the camera has moved.
	process_priority = 100

# The halo becomes a child only in _ready; an inspector freed without entering the tree (a test
# building one bare) would leak it with its mesh and material.
func _notification(what: int) -> void:
	if what == NOTIFICATION_PREDELETE and is_instance_valid(_land_light) and _land_light.get_parent() == null:
		_land_light.free()

func _process(_delta: float) -> void:
	if _open_windows.is_empty() or simulation_node == null:
		return
	for key: String in _open_windows.keys():
		_keep_beside_building(key)

	var absolute_hour := _current_absolute_hour()
	if absolute_hour < 0 or absolute_hour == _last_observed_hour:
		return

	_last_observed_hour = absolute_hour
	_refresh_open_windows()

## Opens the inspector for the building at `world_pos`: with `click`, the building whose
## footprint holds it (`pick_building_at`; nothing on a road or bare ground), otherwise the
## building whose lot center it is (a link). Inspecting the open building again closes it,
## unless `toggle` is false (a link to the building), which keeps it open.
func try_inspect(world_pos: Vector3, screen_pos: Vector2 = Vector2.ZERO, toggle := true, click := true) -> bool:
	var info := {}
	if click:
		# A click inspects the building it lands on, never the nearest one beside it.
		var center = simulation_node.pick_building_at(world_pos.x, world_pos.z)
		if center != null:
			info = simulation_node.get_building_info_at(center.x, center.y)
	else:
		info = simulation_node.get_building_info_at(world_pos.x, world_pos.z)
	if info.is_empty():
		close_window()
		return false

	var key := _building_key(info)
	var entry: Dictionary = _open_windows.get(key, {})
	if not entry.is_empty():
		if toggle:
			_close_entry(key)
		return true

	close_window()
	entry = _create_window_entry(key)
	_open_windows[key] = entry

	_populate(entry, info)
	_update_anchor(entry, info)

	var window: Window = entry["window"]
	if entry.has("body"):
		_fit_window(window, entry["body"])
	if screen_pos == Vector2.ZERO:
		screen_pos = get_viewport().get_mouse_position()
	entry["cursor"] = screen_pos
	_place_window_near_cursor(window, screen_pos)
	window.show()
	_keep_beside_building(key)
	_last_observed_hour = _current_absolute_hour()
	return true

## Whether the inspector currently owns a selection, used by the two-stage Escape action.
func is_inspecting() -> bool:
	return not _open_windows.is_empty()

func close_window() -> void:
	var keys := _open_windows.keys()
	for key_variant in keys:
		_close_entry(str(key_variant))

# Moves the card with its building on the screen, from where it opened or was last dragged to.
func _keep_beside_building(key: String) -> void:
	var entry: Dictionary = _open_windows[key]
	var window: Window = entry["window"]
	var covered := UIStyle.is_game_covered(get_tree())
	if window.visible == covered:
		window.visible = not covered
	var camera := get_viewport().get_camera_3d()
	if covered or camera == null:
		return
	var anchor: Vector3 = entry["anchor_pos"]
	var view := get_viewport().get_visible_rect()
	var at := camera.unproject_position(anchor)
	if camera.is_position_behind(anchor) or not view.has_point(at):
		# A link can open a building that is not in view yet.
		if entry.get("seen", false):
			_close_entry(key)
		return
	if not entry.get("seen", false) or window.position != entry["placed"]:
		entry["seen"] = true
		entry["beside"] = Vector2(window.position) - at
	var last := (view.size - Vector2(window.size)).max(Vector2.ZERO)
	window.position = Vector2i((at + (entry["beside"] as Vector2)).clamp(
		Vector2(0.0, minf(UIStyle.WINDOW_TOP_MARGIN, last.y)), last).round())
	entry["placed"] = window.position

func _refresh_open_windows() -> void:
	var keys := _open_windows.keys()
	for key_variant in keys:
		var key := str(key_variant)
		var entry: Dictionary = _open_windows.get(key, {})
		if entry.is_empty():
			continue

		var anchor_pos: Vector3 = entry.get("anchor_pos", Vector3.ZERO)
		var info: Dictionary = simulation_node.get_building_info_at(anchor_pos.x, anchor_pos.z)
		if info.is_empty():
			_close_entry(key)
			continue

		_populate(entry, info)
		_update_anchor(entry, info)

func _current_absolute_hour() -> int:
	var hour_of_day := floori(float(simulation_node.get_current_minute_of_day()) / 60.0)
	return int(simulation_node.get_current_day()) * 24 + hour_of_day

func _create_window_entry(key: String) -> Dictionary:
	var window := Window.new()
	window.title = "Building"
	window.exclusive = false
	window.visible = false
	window.close_requested.connect(_close_entry.bind(key))
	# The camera keys, zoom and Esc keep working while the window is open.
	UIStyle.keep_keyboard_with_game(window)
	var parts := Card.build(window)
	UIStyle.set_window_base_size(window, Vector2i(CARD_WIDTH, 80), Vector2i(CARD_WIDTH, 80), get_viewport())
	add_child(window)
	window.hide()

	var entry := {
		"window": window,
		"body": window.get_child(0),
		"parts": parts,
		"title_label": parts["title"],
		"stats_body": parts["content"],
		"anchor_pos": Vector3.ZERO,
	}
	return entry

# The card's height follows its content, capped to the screen. No label wraps, so the
# minimum size is right in the same frame and the window is placed at its real size.
func _fit_window(window: Window, body: Control) -> void:
	if not is_instance_valid(window) or not is_instance_valid(body):
		return
	var viewport_size := get_viewport().get_visible_rect().size
	var wanted := body.get_combined_minimum_size()
	window.size = Vector2i(
		maxi(window.min_size.x, int(wanted.x)),
		mini(int(wanted.y), int(viewport_size.y * 0.9))
	)
	# A card that grew must not hang off the bottom of the screen.
	UIStyle.keep_window_bottom_on_screen(window, get_viewport())

func _close_entry(key: String) -> void:
	var entry: Dictionary = _open_windows.get(key, {})
	if entry.is_empty():
		return

	_open_windows.erase(key)
	_land_light.hide_land()
	var window: Window = entry["window"]
	if is_instance_valid(window):
		window.queue_free()

func _update_anchor(entry: Dictionary, info: Dictionary) -> void:
	var at := Vector2(float(info.get("center_x", 0.0)), float(info.get("center_z", 0.0)))
	var y: float = simulation_node.get_world_surface_height(at) if simulation_node.has_method("get_world_surface_height") else 0.0
	entry["anchor_pos"] = Vector3(at.x, y, at.y)

func _building_key(info: Dictionary) -> String:
	return "%.3f:%.3f" % [
		float(info.get("center_x", 0.0)),
		float(info.get("center_z", 0.0)),
	]

func _display_name(info: Dictionary) -> String:
	var asset_display_name := str(info.get("asset_display_name", "")).strip_edges()
	if not asset_display_name.is_empty():
		return asset_display_name
	var asset_id: String = info.get("asset_id", "Building")
	var colon := asset_id.find(":")
	return asset_id.substr(colon + 1) if colon != -1 else asset_id

func _place_window_near_cursor(window: Window, screen_pos: Vector2) -> void:
	UIStyle.place_window_near_cursor(window, screen_pos, get_viewport())

func _populate(entry: Dictionary, info: Dictionary) -> void:
	entry["info"] = info
	var stats_body: VBoxContainer = entry["stats_body"]
	var zone := str(info.get("zone_type", ""))
	_land_light.show_land(info.get("land", []))
	(entry["title_label"] as Label).text = _display_name(info)
	var look := Card.look_for(zone, SceneLighting.current_sun_elevation_deg < NIGHT_SUN_DEG)
	var parts: Dictionary = entry.get("parts", {})
	if not parts.is_empty():
		Card.set_look(parts, look)
		(parts["subtitle"] as Label).text = _subtitle(info)

	for child in stats_body.get_children():
		stats_body.remove_child(child)
		child.queue_free()

	var card := Card.new(stats_body, look)
	_add_notices(card, info)
	# A site being built holds nobody and nothing yet.
	if not info.get("under_construction", false) or _residents(info) + int(info.get("worker_count", 0)) > 0:
		_add_service(card, info)
		_add_food_aid(card, info)
		_add_people(card, info)
		_add_happiness(card, info)
		_add_goods(card, info)
		_add_utility(card, info)
		_add_site(card, info)
		_add_garbage(card, info)
		_add_facts(card, info)
	if entry.has("body"):
		_fit_window(entry["window"], entry["body"])

# "Level 1", after what the building is when its name and colour may not say it.
func _subtitle(info: Dictionary) -> String:
	var level := "Level %d" % int(info.get("level", 0)) if int(info.get("level", 0)) > 0 else ""
	var kind := ""
	var service := str(info.get("utility_service", ""))
	var zone := str(info.get("zone_type", ""))
	if not service.is_empty():
		kind = "%s utility" % service.capitalize()
	elif info.has("graves"):
		kind = "Cemetery"
	elif info.has("hospital_beds"):
		kind = "Hospital"
	elif info.has("school_places"):
		kind = "University" if info.get("is_university", false) else "School"
	elif info.has("forest_summary"):
		kind = "Forestry"
	elif info.has("field_resource"):
		kind = "Farm"
	elif info.has("extractor_resource"):
		kind = "%s pit" % _resource_label(str(info["extractor_resource"]))
	elif not zone in ["residential", "commercial", "industrial"]:
		kind = zone.capitalize()
	if kind.is_empty() or level.is_empty():
		return kind + level
	return "%s, %s" % [kind, level.to_lower()]

# Whether the city pays for all of it: it has no budget, stock, sales or profit to show.
func _is_city_service(info: Dictionary) -> bool:
	return info.has("graves") or info.has("school_places") or info.has("hospital_beds")

func _is_home(info: Dictionary) -> bool:
	return str(info.get("zone_type", "")) == "residential"

func _residents(info: Dictionary) -> int:
	return int(info.get("child_count", 0)) + int(info.get("adult_count", 0)) + int(info.get("elder_count", 0))

# Out of use altogether: what it lacks is then no news, so its rows are not marked.
func _is_dead(info: Dictionary) -> bool:
	return info.get("broken", false) or info.get("economy_broken", false) or info.get("is_deserted", false)

# ── Rows ────────────────────────────────────────────────────────────────────

# The states of the whole building.
func _add_notices(card: Card, info: Dictionary) -> void:
	if info.get("broken", false):
		card.notice("Its asset pack is missing", Card.Tone.BROKEN)
	if info.get("economy_broken", false):
		card.notice("Its economy profile is missing", Card.Tone.BROKEN)
	if info.get("is_deserted", false):
		card.notice("Deserted")
	if info.get("pending_redevelopment", false):
		var days := int(info.get("rezone_grace_days", 0))
		card.notice("Rezoned, rebuilt in %d %s" % [days, "day" if days == 1 else "days"])
	if info.get("under_construction", false):
		var hours := int(info.get("construction_remaining_hours", 0))
		var progress := float(info.get("construction_progress", 0.0))
		card.row("Under construction", "%d %s left" % [hours, "hour" if hours == 1 else "hours"],
			Card.meter(progress), "%.0f%%" % (progress * 100.0))
	if _is_dead(info):
		return
	if info.get("budget_distress", false) or str(info.get("business_status", "")) == "Distressed":
		card.notice("Out of money")
	if str(info.get("business_status", "")) == "Storage full":
		card.notice("Storage full")
	if info.get("school_understaffed", false):
		card.notice("Too few staff: today does not count")
	if str(info.get("hospital_state", "")) == "too_few_staff":
		card.notice("Too few staff: nobody is healed today")

# A cemetery's graves and hearses, a school's pupils against its places, or a hospital's patients
# against its beds and its ambulances. Without a usable bay there is no hearse and no ambulance.
func _add_service(card: Card, info: Dictionary) -> void:
	if info.has("graves"):
		var graves := int(info["graves"])
		var used := int(info.get("graves_used", 0))
		card.row("Graves in use", UIStyle.thousands(used), Card.meter(float(used) / maxi(graves, 1)),
			"of %s" % UIStyle.thousands(graves))
		card.line("Buried yesterday", str(int(info.get("buried_yesterday", 0))))
		card.line("Graves free again tomorrow", str(int(info.get("graves_free_tomorrow", 0))))
		var hearses := int(info.get("hearses", 0))
		if hearses > 0:
			card.line("Hearses out", "%d of %d" % [int(info.get("hearses_out", 0)), hearses])
			card.line("Bodies waiting", str(int(info.get("bodies_waiting", 0))))
	if info.has("school_places"):
		var places := int(info["school_places"])
		var pupils := int(info.get("pupils", 0))
		card.row("Students" if info.get("is_university", false) else "Pupils", UIStyle.thousands(pupils),
			Card.meter(float(pupils) / maxi(places, 1)), "of %s places" % UIStyle.thousands(places))
	if info.has("hospital_beds"):
		var beds := int(info["hospital_beds"])
		var patients := int(info.get("patients", 0))
		card.row("Patients", UIStyle.thousands(patients), Card.meter(float(patients) / maxi(beds, 1)),
			"of %s beds" % UIStyle.thousands(beds))
		var ambulances := int(info.get("ambulances", 0))
		var waiting := int(info.get("ambulances_waited_for", 0))
		if ambulances > 0:
			card.line("Ambulances", "%d of %d out" % [int(info.get("ambulances_out", 0)), ambulances]
				+ (", %d waiting" % waiting if waiting > 0 else ""))

# A church's food aid: its line, the households served today, and its hours and crew or, in their
# place, why it hands nothing out.
func _add_food_aid(card: Card, info: Dictionary) -> void:
	if not info.has("food_aid_state"):
		return
	var state: String = {
		"closed_by_policy": "Closed by policy",
		"no_workers": "Closed: no workers",
		"no_money": "Stopped: the city has no money",
		"no_food": "The shops have no food",
	}.get(info["food_aid_state"], "Open %s to %s, %d of %d workers" % [
		_time(int(info["food_aid_open_minute"])), _time(int(info["food_aid_close_minute"])),
		int(info.get("worker_count", 0)), int(info.get("worker_capacity", 0))])
	# The day's count is the city's, so it says so where there are several churches.
	card.row("Food aid", "In line: %s, on the way: %s" % [
		UIStyle.thousands(int(info["food_aid_in_line"])), UIStyle.thousands(int(info["food_aid_on_way"]))],
		null, "", "", Card.Tone.PLAIN, "Served today%s: %s\n%s" % [
			", all churches" if int(info["food_aid_churches"]) > 1 else "",
			_households(int(info["food_aid_served_today"])), state])

# The households' members by age, oldest first, a line each; Rust lists the first twelve.
func _household_ages(info: Dictionary) -> String:
	var lines: PackedStringArray = []
	for ages: PackedInt32Array in info.get("household_ages", []):
		lines.append(", ".join(Array(ages).map(func(age: int) -> String: return str(age))))
	if lines.is_empty():
		return ""
	var more := int(info.get("household_count", 0)) - lines.size()
	if more > 0:
		lines.append("and %d more" % more)
	return "Ages by home\n" + "\n".join(lines)

# The words of the causes of happiness, by the keys Rust gives them (docs/happiness.md).
const HAPPINESS_WORDS := {
	"no_food": "No food at home",
	"food_aid": "Lives on food aid",
	"savings_low": "Savings nearly gone",
	"savings_good": "Money saved",
	"power_unpaid": "Unpaid power bill",
	"no_work": "No work",
	"some_without_work": "One adult without work",
	"little_support": "Little support from the city",
	"trip_short": "Short trip to work",
	"trip_long": "Long trip to work",
	"trip_very_long": "Very long trip to work",
	"store_near": "Grocery store near",
	"store_far": "Grocery store far",
	"no_store": "No grocery store",
	"no_school_place": "No school place",
	"services_near": "Services near",
	"smoke": "Smoke",
	"noise": "Noise",
	"no_home": "No home",
	"garbage_left": "Garbage not collected",
	"dirty_streets": "Dirty streets",
	"dead_outside": "Dead not buried in the city",
	"ill_without_care": "Ill without care",
}

# How happy its households are and why, the largest cause first; Rust gives the means of several.
func _add_happiness(card: Card, info: Dictionary) -> void:
	if not info.has("happiness"):
		return
	card.row("Happiness", str(int(info["happiness"])), null,
		["Falling", "", "Rising"][int(info["happiness_direction"]) + 1])
	for cause: Array in info["happiness_causes"]:
		var words: String = HAPPINESS_WORDS.get(str(cause[0]), str(cause[0]))
		if str(cause[0]) == "services_near" and info.has("services_bought"):
			words += " (%d of %d)" % [int(info["services_served"]), int(info["services_bought"])]
		card.line(words, "%+d" % int(cause[1]))
	if info.has("happiness_to_rise"):
		card.line("Needs happiness %d to improve" % int(info["happiness_to_rise"]), "")

# Who lives here, then who works here.
func _add_people(card: Card, info: Dictionary) -> void:
	var dead := _is_dead(info)
	if _is_home(info) or info.has("field_resource"):
		var adults := int(info.get("adult_count", 0))
		var children := int(info.get("child_count", 0))
		var elders := int(info.get("elder_count", 0))
		var residents := adults + children + elders
		var homes := int(info.get("household_capacity", 0))
		card.row("Residents", str(residents), Card.people(adults, children, elders),
			"%d of %d" % [int(info.get("household_count", 0)), homes] if homes > 1 else "", "Homes",
			Card.Tone.PLAIN, "", _household_ages(info))
		if residents > Card.PEOPLE_MAX:
			card.cells([["Adults", str(adults)], ["Children", str(children)], ["Elders", str(elders)]], false)
	if _is_home(info):
		return
	var workers := int(info.get("worker_count", 0))
	var jobs := int(info.get("worker_capacity", 0))
	var open_jobs := int(info.get("business_active_worker_capacity", jobs))
	if dead and workers == 0 or jobs <= 0 and workers <= 0:
		return
	# A plant's active jobs follow its funding, so its workers stand alone.
	var is_plant := str(info.get("utility_service", "")) == "power"
	var short: bool = not dead and open_jobs > 0 and workers * 2 < open_jobs
	var note := ""
	if not is_plant and open_jobs < jobs:
		note = "%d of %d jobs open" % [open_jobs, jobs]
		if str(info.get("business_status", "")) == "Demand-limited":
			note += ", low demand"
	# A hospital's jobs follow its patients.
	if str(info.get("hospital_state", "")) == "no_patients":
		note = "No patients"
	card.row("Workers", str(workers) if is_plant or open_jobs <= 0 else "%d of %d" % [workers, open_jobs],
		Card.people(workers, 0, 0, 0 if is_plant else maxi(0, open_jobs - workers)),
		"%.0f%%" % (float(info["business_production_ratio"]) * 100.0) if info.has("business_production_ratio") and not _is_city_service(info) else "",
		"Output", Card.Tone.WARN if short else Card.Tone.PLAIN, note)
	# The jobs of a workplace that has them at several levels, the highest first.
	if info.has("job_levels"):
		var levels: PackedInt32Array = info["job_levels"]
		var filled: PackedInt32Array = info["job_levels_filled"]
		for level in [2, 1, 0]:
			if levels[level] > 0:
				card.line(["Other jobs", "School jobs", "University jobs"][level], "%d of %d" % [filled[level], levels[level]])

# A household's food, then a business's stocks: what it uses by the days left, the rest by weight.
func _add_goods(card: Card, info: Dictionary) -> void:
	var dead := _is_dead(info)
	var households := int(info.get("household_count", 0))
	if households > 0:
		var days := float(info.get("household_stock_days_avg", 0.0))
		card.row("Supplies, average" if households > 1 else _resource_label("household_supplies"), _days(days),
			Card.shelf("household_supplies", days, Card.SHELF_DAYS),
			_quantity(float(info.get("household_stock_total", 0.0)), "kg"), "",
			Card.Tone.WARN if days < HOME_LOW_DAYS and not dead else Card.Tone.PLAIN, _shopping_note(info))
		_add_home_food_aid(card, info)
	var inputs := []
	var others := []
	for item: Dictionary in info.get("inventory", []):
		var daily := float(item.get("daily_input_units", 0.0))
		if daily > 0.0 and not dead:
			inputs.append([item, float(item.get("amount", 0.0)) / daily])
		elif float(item.get("amount", 0.0)) > 0.0:
			others.append(item)
	# Rust says when inputs hold the business up; the one that runs out first is then marked too.
	var lowest := INF
	if str(info.get("business_status", "")) == "Needs inputs":
		for input: Array in inputs:
			lowest = minf(lowest, input[1])
	for input: Array in inputs:
		var item: Dictionary = input[0]
		var days: float = input[1]
		var low := days < INPUT_LOW_DAYS or days == lowest
		card.row(_resource_label(str(item.get("name", "?"))), _days(days), Card.shelf(str(item.get("name", "")), days),
			_quantity(float(item.get("amount", 0.0)), str(item.get("unit", ""))), "",
			Card.Tone.WARN if low else Card.Tone.PLAIN, "",
			"Uses %s a day" % _quantity(float(item["daily_input_units"]), str(item.get("unit", ""))))
	for item: Dictionary in others:
		card.line(_resource_label(str(item.get("name", "?"))),
			_quantity(float(item.get("amount", 0.0)), str(item.get("unit", ""))))

# A home whose household is on food aid says when it last got a basket, one of several how many are.
func _add_home_food_aid(card: Card, info: Dictionary) -> void:
	var aided := int(info.get("households_on_food_aid", 0))
	if aided <= 0:
		return
	var households := int(info.get("household_count", 0))
	var last := int(info.get("food_aid_last_day", -1))
	if households > 1:
		card.line("Food aid", "%d of %d households" % [aided, households])
	else:
		card.line("Food aid", "Last on day %d" % last if last >= 0 else "First basket on the way")

# What the households are doing about their food, and the worst off of several.
func _shopping_note(info: Dictionary) -> String:
	var parts: PackedStringArray = []
	if int(info.get("household_count", 0)) > 1:
		parts.append("Lowest household %s" % _days(float(info.get("household_stock_days_min", 0.0))).to_lower())
	match str(info.get("household_replenishment_state", "")):
		"Needs restock": parts.append("Needs a shopping trip")
		"Waiting for shopper": parts.append("Waiting for shopper")
		"Shopping to store": parts.append("Shopper on the way to the store")
		"Shopping returning": parts.append("Shopper on the way home")
		"Unresolved shortage": parts.append("Shopping failed")
		"Mixed": parts.append("%d homes restocking" % int(info.get("household_replenishment_active", 0)))
	return "\n".join(parts)

# A utility's state, and a power plant's output and funding.
func _add_utility(card: Card, info: Dictionary) -> void:
	if not info.has("utility_service"):
		return
	if not info.get("utility_service_available", false) and not _is_dead(info):
		card.notice("Not running")
	if str(info["utility_service"]) != "power":
		return
	var produced := maxf(float(info.get("utility_power_production_today", 0.0)), 0.0)
	var used := clampf(float(info.get("utility_power_consumed_today", 0.0)), 0.0, produced)
	card.row("Used today", _electricity_quantity(used, "kWh", "MWh"),
		Card.meter(used / produced if produced > 0.0 else 0.0),
		_electricity_quantity(produced, "kWh", "MWh"), "Produced")
	if info.has("power_staffed_capacity_kw"):
		card.line("Staffed capacity", _electricity_quantity(float(info["power_staffed_capacity_kw"]), "kW", "MW"))
	if info.has("service_funding_effective"):
		var made := card.slider("Funding", clampf(float(info["service_funding_effective"]), 0.0, 1.0))
		var slider: HSlider = made[0]
		slider.value_changed.connect(_on_service_funding_slider_changed.bind(
			made[1], float(info.get("center_x", 0.0)), float(info.get("center_z", 0.0)), str(info["utility_service"])))
		slider.drag_ended.connect(_on_service_funding_slider_drag_ended)

# A pit's reserve or a farm's field, with the button that edits it.
func _add_site(card: Card, info: Dictionary) -> void:
	if info.has("extractor_resource"):
		if info.get("extractor_has_site", false):
			var total := maxf(float(info.get("extractor_total_reserve_units", 0.0)), 0.0)
			var left := maxf(float(info.get("extractor_available_reserve_units", 0.0)), 0.0)
			card.row("Left in the pit", _quantity(left, "kg"),
				Card.meter(left / total if total > 0.0 else 0.0), "of %s" % _quantity(total, "kg"), "",
				Card.Tone.WARN if left <= 0.0 and not _is_dead(info) else Card.Tone.PLAIN)
			card.line("Pit area", _area(float(info.get("extractor_area_m2", 0.0))))
		else:
			card.notice("No pit")
	if info.has("field_resource"):
		if info.get("field_has_site", false):
			var forest: bool = info.has("forest_summary")
			card.line("Forest area" if forest else "%s field" % _resource_label(str(info["field_resource"])),
				_area(float(info.get("field_area_m2", 0.0))))
			# A forest area's standing forest and what it gives a day.
			if forest:
				card.line("Yield", str(info["forest_summary"]))
			if info.has("log_pile"):
				card.line("Log pile", str(info["log_pile"]))
			card.button("Edit area" if forest else "Edit field", func() -> void: get_node("../InputManager").edit_farm_field(info))
		else:
			card.notice("No field")

# How full its bins are, in yellow while garbage lies beside them.
func _add_garbage(card: Card, info: Dictionary) -> void:
	if not info.has("garbage_bins"):
		return
	if info.get("garbage_spilled", false):
		card.row("Garbage", "Bin knocked over", null, "", "", Card.Tone.WARN)
		return
	var days := int(info["garbage_days"])
	card.row("Garbage", "%d of %d bins full" % [int(info["garbage_full"]), int(info["garbage_bins"])], null, "", "",
		Card.Tone.WARN if days >= 0 else Card.Tone.PLAIN,
		"Not emptied for %d %s" % [days, "day" if days == 1 else "days"] if days > 0 else "")

# Money, power, parking and loading bays.
func _add_facts(card: Card, info: Dictionary) -> void:
	var home := _is_home(info)
	var households := int(info.get("household_count", 0))
	var arrears := float(info.get("household_power_arrears", 0.0))
	# Only what is a dollar as printed.
	if roundi(arrears) > 0:
		card.line("Unpaid power bills", _money(arrears), Card.Tone.WARN)
	# Of several households the mean, and the poorest, which the mean hides.
	if households > 1:
		card.line("Money per household", _money(float(info.get("household_budget_avg", 0.0))), Card.Tone.PLAIN,
			"%s in all homes" % _money(float(info.get("household_budget_total", 0.0))))
		card.line("Poorest household", _money(float(info.get("household_budget_min", 0.0))))
	var facts := []
	var city := _is_city_service(info)
	if info.has("daily_wages"):
		facts.append(["Wages a day", _money(float(info["daily_wages"]))])
	if info.get("business_summary", false) and not city:
		facts.append(["Today", _signed_money(float(info.get("business_profit_today", 0.0)))])
		facts.append(["Yesterday", _signed_money(float(info.get("business_profit_yesterday", 0.0)))])
	if not home and not city and info.has("operating_budget"):
		facts.append(["In the bank", _money(float(info["operating_budget"]))])
	if households == 1:
		facts.append(["Money" if home else "Family money", _money(float(info.get("household_budget_avg", 0.0)))])
	if info.has("utility_service"):
		facts.append(["Revenue", _money(float(info.get("utility_local_revenue", 0.0)))])
		facts.append(["City pays", _money(float(info.get("city_input_cost_today", 0.0))), "Inputs the city paid for today"])
	if info.has("electricity_consumption_kwh"):
		facts.append(["Power", _electricity_quantity(float(info["electricity_consumption_kwh"]), "kWh", "MWh"),
			"Used yesterday for %s\n%s local, %s imported" % [
				_money(float(info.get("electricity_cost", 0.0))),
				_electricity_quantity(float(info.get("electricity_local_kwh", 0.0)), "kWh", "MWh"),
				_electricity_quantity(float(info.get("electricity_imported_kwh", 0.0)), "kWh", "MWh")]])
	if info.has("parking_valid_places"):
		facts.append(["Parking", str(info["parking_valid_places"])])
	if info.has("dock_bays"):
		var usable := int(info.get("dock_usable", 0))
		var bays := int(info["dock_bays"])
		facts.append(["Loading bays", str(bays) if usable == bays else "%d of %d" % [usable, bays],
			"\n".join(info.get("dock_drives", PackedStringArray()))])
	card.cells(facts, true, [1.35, 1.0, 0.75] if home else [1.0, 1.0, 1.0])
	_add_rejected(card, "parking place", info.get("parking_rejected", PackedStringArray()))
	_add_rejected(card, "loading bay", info.get("dock_rejected", PackedStringArray()))

# How many places the lot could not use, with Rust's reasons in the tooltip.
func _add_rejected(card: Card, what: String, reasons: PackedStringArray) -> void:
	if not reasons.is_empty():
		card.line("Unusable %ss" % what, str(reasons.size()), Card.Tone.PLAIN, "\n".join(reasons))

# ── Formatting ──────────────────────────────────────────────────────────────

func _electricity_quantity(amount: float, small_unit: String, large_unit: String) -> String:
	if absf(amount) >= 1000.0:
		return "%s %s" % [_short(amount / 1000.0), large_unit]
	return "%s %s" % [_short(amount), small_unit]

func _money(amount: float) -> String:
	return "%s$%s" % ["−" if roundi(amount) < 0 else "", UIStyle.thousands(absi(roundi(amount)))]

func _signed_money(amount: float) -> String:
	return ("+" if roundi(amount) > 0 else "") + _money(amount)

func _resource_label(resource_id: String) -> String:
	if resource_id == "household_supplies":
		return "Groceries"
	return resource_id.replace("_", " ").to_lower().left(1).to_upper() + resource_id.replace("_", " ").to_lower().substr(1)

# Kilograms turn into tonnes from a thousand up; other units stay as they are.
func _quantity(amount: float, unit: String) -> String:
	if unit == "kg" and absf(amount) >= 1000.0:
		return "%s t" % _short(amount / 1000.0)
	return ("%s %s" % [_short(amount), unit]).strip_edges()

# One decimal below a hundred, and none when it is zero.
func _short(amount: float) -> String:
	if absf(amount) >= 99.95 or is_equal_approx(snappedf(amount, 0.1), roundf(amount)):
		return UIStyle.thousands(roundi(amount))
	return "%.1f" % amount

func _days(days: float) -> String:
	var hours := roundi(days * 24.0)
	if hours <= 0:
		return "None"
	if hours < 24:
		return "%d %s" % [hours, "hour" if hours == 1 else "hours"]
	var text := str(roundi(days)) if days >= 9.95 else _short(days)
	return "%s %s" % [text, "day" if text == "1" else "days"]

# A minute of the day as the clock shows it.
func _time(minute: int) -> String:
	return "%02d:%02d" % [minute / 60, minute % 60]

func _households(count: int) -> String:
	return "%s %s" % [UIStyle.thousands(count), "household" if count == 1 else "households"]

func _area(square_metres: float) -> String:
	return "%s m²" % UIStyle.thousands(roundi(maxf(square_metres, 0.0)))

# ── Edits ───────────────────────────────────────────────────────────────────

func apply_field_edit(building_id: int, details: Dictionary) -> void:
	# Merge the bounded edit response; avoid querying all occupants on every release.
	for entry: Dictionary in _open_windows.values():
		var info: Dictionary = entry.get("info", {})
		if int(info.get("building_id", -1)) != building_id:
			continue
		if info.get("center_x") != details.get("center_x") or info.get("center_z") != details.get("center_z"):
			continue
		info.merge(details, true)
		_populate(entry, info)

func _on_service_funding_slider_changed(
	new_value: float,
	value_label: Label,
	center_x: float,
	center_z: float,
	service_id: String
) -> void:
	if is_instance_valid(value_label):
		value_label.text = "%.0f%%" % (new_value * 100.0)
	if simulation_node != null:
		simulation_node.set_building_service_funding_override_at(
			center_x,
			center_z,
			service_id,
			new_value
		)

func _on_service_funding_slider_drag_ended(_value_changed: bool) -> void:
	call_deferred("_refresh_open_windows")
