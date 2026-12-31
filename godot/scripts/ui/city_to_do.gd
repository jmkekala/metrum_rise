# SPDX-License-Identifier: GPL-3.0-or-later

## What the player can act on in the city right now (docs/ui.md "The city's phone"): one row for each
## kind of thing, in the order of `KINDS`, asked again every second while the phone is open and every few
## while it is down. A view only: Rust counts, this words it.
##
## Rust methods called: get_waiting_dead(), get_garbage_overview(), get_burial_warnings(),
## get_gridlock_report(), get_stranded_walkers_report(), get_schooling_warnings(),
## get_care_warnings(), get_growth_overview(), get_city_calls(), set_player_is_told_of_dead(), get_nearest_waste_station(),
## get_service_building_assets()
extends Node

const DriveTaxi := preload("res://scripts/tools/drive_taxi.gd")
const CityStatusPanel := preload("res://scripts/ui/city_status_panel.gd")

## The rows changed.
signal changed
## Everything was read again.
signal asked

const KINDS: Array[String] = ["dead", "jam", "stranded", "closing", "cut_off", "loss", "bins", "graves", "hearses", "beds", "ambulances", "school", "jobs", "lots", "shops"]
const ASK_OPEN_S := 1.0
const ASK_DOWN_S := 4.0
# Bins count from so many days on, as the signs over the buildings do.
const BINS_DAYS := 2
const MOST_DEAD := 20
# What the buttons build, as Rust knows them: a class, and the end of an asset's id.
const CEMETERY := "cemetery"
const STATION := "building.government.jateasema"
const HEALTHCARE := "healthcare"
const EDUCATION := "education"
const UNIVERSITY := "university"
const HOMES := "value:1"
const SHOPS := {"low": "value:4", "medium": "value:5", "high": "value:6"}
# So few jobs nobody may hold are no reason to call.
const FEWEST_JOBS := 5
# The path a player lays to them, as the menu knows it.
const FOOTPATH := "type:builtin:walkway"
# A longer name would push the rest of the line out.
const LONGEST_NAME := 13
# What Rust's words are called here.
const CAUSES := {"inputs": "Short of supplies", "customers": "Too few customers", "costs": "Costs more than it earns"}
const COSTS := {"electricity": "electricity", "roads": "road upkeep", "wages": "wages", "pensions": "pensions",
	"unemployment": "unemployment", "children": "child benefits", "food_aid": "food aid"}
const WANTED := {"household_supplies": "a food shop", "health_essentials": "a pharmacy", "personal_services": "a barber",
	"health_care": "a health centre", "car_services": "a car service"}
const MOST_STREETS := 1000

var simulation_node: Node
## Whether somebody looks.
var is_watched := false:
	set(value):
		if value and not is_watched:
			_wait_s = 0.0
			# The packs can change between two looks.
			_assets = null
		is_watched = value
## Whether the player is told of the dead: the cemeteries leave a body to them then.
var tells := false:
	set(value):
		if value != tells:
			_wait_s = 0.0
		tells = value
## What there is: `kind`, `title`, `detail`, and `at`, the place, where it has one. The dead have
## `dead`, the first as Rust gave them, and `who`, all of them. `deed` is what the player can do about
## it: its `text`, and `drive`, the vehicle, or `page` and `key`, what to pick in the build menu.
var rows: Array[Dictionary] = []

var _wait_s := 0.0
var _found := {}
var _told := false
var _assets: Variant


func _process(delta: float) -> void:
	_wait_s -= delta
	if _wait_s <= 0.0 and simulation_node != null and simulation_node.has_method("get_waiting_dead"):
		_wait_s = ASK_OPEN_S if is_watched else ASK_DOWN_S
		ask()


## Another city is loaded.
func forget_city() -> void:
	_found.clear()
	_told = false
	_wait_s = 0.0
	_list()


## Reads everything now. What cannot be told now stays as it was.
func ask() -> void:
	if tells != _told and simulation_node.set_player_is_told_of_dead(tells):
		_told = tells
	# From one point always, so that the order stays as the camera moves.
	var dead: Variant = simulation_node.get_waiting_dead(Vector3.ZERO, MOST_DEAD)
	if dead is Dictionary:
		_found["dead"] = dead_row(dead["dead"])
	var garbage: Variant = simulation_node.get_garbage_overview(MOST_STREETS)
	if garbage is Dictionary:
		var bins := bins_row(garbage["streets"])
		if not bins.is_empty():
			bins["deed"] = _bins_deed(bins["at"])
		_found["bins"] = bins
	_found["jam"] = jam_row(simulation_node.get_gridlock_report())
	_found["stranded"] = stranded_row(simulation_node.get_stranded_walkers_report())
	var burials: Dictionary = simulation_node.get_burial_warnings()
	_found["graves"] = _with_deed(graves_row(burials), "Build a cemetery", _is_cemetery)
	_found["hearses"] = _with_deed(hearses_row(burials), "Build a cemetery", _is_cemetery)
	var care: Dictionary = simulation_node.get_care_warnings()
	_found["beds"] = _with_deed(beds_row(care), "Build a hospital", _is_hospital)
	_found["ambulances"] = _with_deed(ambulances_row(care), "Build a hospital", _is_hospital)
	var schooling: Dictionary = simulation_node.get_schooling_warnings()
	_found["school"] = _with_deed(school_row(schooling), "Build a school", _is_school)
	_found["jobs"] = _with_deed(jobs_row(schooling), "Build a school", _is_school)
	var calls: Variant = simulation_node.get_city_calls()
	if calls is Dictionary:
		_found["closing"] = closing_row(calls["closing"])
		_found["cut_off"] = cut_off_row(calls["cut_off"])
		_found["loss"] = loss_row(calls["loss"])
		_found["shops"] = shops_row(calls["shop"])
	_found["lots"] = lots_row(simulation_node.get_growth_overview())
	_list()
	asked.emit()


func _list() -> void:
	var list: Array[Dictionary] = []
	for kind in KINDS:
		if not _found.get(kind, {}).is_empty():
			list.append(_found[kind])
	if list != rows:
		rows = list
		changed.emit()


# Collecting them needs a station to bring them to.
func _bins_deed(at: Vector3) -> Dictionary:
	# Nobody sees the button while the phone is down.
	if not is_watched:
		return {}
	var station: Variant = simulation_node.get_nearest_waste_station(at)
	if station is bool:
		return _found.get("bins", {}).get("deed", {})
	if not station.is_empty():
		return {"text": "Drive the garbage truck", "drive": "garbage"}
	return _build_deed("Build a waste station", func(asset: Dictionary) -> bool: return str(asset["asset_id"]).ends_with(STATION))


func _with_deed(row: Dictionary, text: String, fits: Callable) -> Dictionary:
	if not row.is_empty():
		row["deed"] = _build_deed(text, fits)
	return row


static func _is_cemetery(asset: Dictionary) -> bool:
	return asset.get("service_class", "") == CEMETERY


static func _is_hospital(asset: Dictionary) -> bool:
	return asset.get("service_class", "") == HEALTHCARE


# A university has no places for children.
static func _is_school(asset: Dictionary) -> bool:
	return asset.get("service_class", "") == EDUCATION and not str(asset["asset_id"]).contains(UNIVERSITY)


# Picks the first building `fits` takes; without one there is no button.
func _build_deed(text: String, fits: Callable) -> Dictionary:
	if not is_watched:
		return {}
	if _assets == null:
		_assets = simulation_node.get_service_building_assets()
	for asset: Dictionary in _assets:
		if fits.call(asset):
			return {"text": text, "page": "buildings", "key": "a:" + str(asset["asset_id"])}
	return {}


## Those who died and wait: the first by name, all of them in the second line.
static func dead_row(dead: Array) -> Dictionary:
	if dead.is_empty():
		return {}
	var home: Dictionary = dead[0]["home"]
	var who := DriveTaxi.name_of(home["id"], int(home["id"]) % 4)
	return {"kind": "dead", "title": who + " has died", "at": home["stop"], "dead": dead[0],
		"deed": {"text": "Drive the hearse", "drive": "hearse"}, "who": dead.map(func(one: Dictionary) -> int: return one["home_key"]),
		"detail": "Waiting to be fetched" if dead.size() == 1 else "%d waiting to be fetched" % dead.size()}


## The streets whose bins have overflowed for days, the worst first.
static func bins_row(streets: Array) -> Dictionary:
	var left := streets.filter(func(street: Dictionary) -> bool: return int(street["days"]) >= BINS_DAYS)
	if left.is_empty():
		return {}
	var count := 0
	for street: Dictionary in left:
		count += int(street["buildings"])
	return {"kind": "bins", "title": "Bins overflowing", "at": left[0]["at"],
		"detail": "%d building%s, up to %d days" % [count, "" if count == 1 else "s", int(left[0]["days"])]}


static func graves_row(warnings: Dictionary) -> Dictionary:
	var count := int(warnings.get("no_grave", 0))
	return {} if count == 0 else {"kind": "graves", "title": "No free graves", "detail": "%d buried outside the city" % count}


static func hearses_row(warnings: Dictionary) -> Dictionary:
	var count := int(warnings.get("not_fetched", 0))
	return {} if count == 0 else {"kind": "hearses", "title": "Too few hearses", "detail": "%d not fetched in time" % count}


static func beds_row(warnings: Dictionary) -> Dictionary:
	var count := int(warnings.get("no_bed", 0))
	return {} if count == 0 else {"kind": "beds", "title": "Too few hospital beds", "detail": "%d ill without a bed" % count}


static func ambulances_row(warnings: Dictionary) -> Dictionary:
	var count := int(warnings.get("no_ambulance", 0))
	return {} if count == 0 else {"kind": "ambulances", "title": "Too few ambulances", "detail": "%d waited a day" % count}


static func school_row(warnings: Dictionary) -> Dictionary:
	var count := int(warnings.get("children", 0))
	return {} if count == 0 else {"kind": "school", "title": "Too few schools",
		"detail": "%d without a place" % count}


## Open jobs that ask for schooling nobody without a job has.
static func jobs_row(warnings: Dictionary) -> Dictionary:
	var count := int(warnings.get("jobs", 0))
	return {} if count < FEWEST_JOBS else {"kind": "jobs", "title": "%d jobs stay empty" % count, "detail": "Nobody has the schooling"}


## Adults without a job whom no way on foot leads to jobs they could have.
static func cut_off_row(cut_off: Dictionary) -> Dictionary:
	var count := int(cut_off.get("count", 0))
	return {} if count < FEWEST_JOBS else {"kind": "cut_off", "title": "%d people can't get to work" % count, "at": cut_off["at"],
		"detail": "No way there on foot", "deed": {"text": "Build a footpath", "page": "roads", "key": FOOTPATH}}


## The businesses that close for good unless the day ends better, and what the first is short of.
static func closing_row(closing: Dictionary) -> Dictionary:
	if closing.is_empty():
		return {}
	var why: String = CAUSES.get(closing["cause"], "")
	if closing["cause"] == "workers":
		why = "No workers" if int(closing["workers"]) == 0 else "Only %d of %d workers" % [closing["workers"], closing["jobs"]]
	var count := int(closing["count"])
	if count > 1:
		return {"kind": "closing", "title": "%d businesses may close" % count, "at": closing["at"], "detail": "One: " + why.to_lower()}
	var name := str(closing["name"])
	return {"kind": "closing", "title": ("A business" if name.length() > LONGEST_NAME else name) + " may close", "at": closing["at"], "detail": why}


## What running the city loses a day, when its money will not last.
static func loss_row(loss: Dictionary) -> Dictionary:
	return {} if loss.is_empty() else {"kind": "loss", "title": "Losing $%s a day" % CityStatusPanel.format_currency(loss["day"]),
		"detail": "Biggest cost: " + COSTS[loss["cost"]], "deed": {"text": "Open Economy", "window": "economy"}}


## The shop residents miss while no free lot can take it.
static func shops_row(shop: Dictionary) -> Dictionary:
	return {} if shop.is_empty() else {"kind": "shops", "title": "People want " + WANTED.get(shop["good"], "more shops"),
		"detail": "No free lots for shops", "deed": {"text": "Zone shops", "page": "zoning", "key": SHOPS[shop["density"]]}}


## The junctions where traffic is locked with no way out.
static func jam_row(report: Dictionary) -> Dictionary:
	var count: int = report["junctions"].size()
	return {} if count == 0 else {"kind": "jam", "title": "Traffic is stuck", "at": report["positions"][0],
		"detail": "At %d junction%s" % [count, "" if count == 1 else "s"]}


## People on foot without a way home, and those who wait on the road for a home after an eviction.
static func stranded_row(report: Dictionary) -> Dictionary:
	var walkers := int(report["stranded"])
	var homeless := int(report.get("waiting_for_home", 0))
	var need := "" if homeless == 0 else "%d need%s a home" % [homeless, "s" if homeless == 1 else ""]
	if walkers == 0:
		return {} if homeless == 0 else {"kind": "stranded", "title": need, "detail": "Waiting on the road"}
	return {"kind": "stranded", "title": "%d can't get home" % walkers, "at": report["positions"][0],
		"detail": "Waiting on foot" if need.is_empty() else "Waiting on foot, " + need}


static func lots_row(growth: Dictionary) -> Dictionary:
	var figures: Dictionary = growth.get("residential", {}).get("figures", {})
	var wanted := int(figures.get("housing_needed", 0))
	# Without `free_lots` nothing has been assessed yet.
	if wanted == 0 or int(figures.get("free_lots", 1)) > 0:
		return {}
	return {"kind": "lots", "title": "No free lots for homes", "detail": "%d home%s wanted" % [wanted, "" if wanted == 1 else "s"],
		"deed": {"text": "Zone homes", "page": "zoning", "key": HOMES}}
