# SPDX-License-Identifier: GPL-3.0-or-later

## What the player can act on in the city right now (docs/ui.md "The city's phone"): one row for each
## kind of thing, in the order of `KINDS`, asked again every second while the phone is open. A view
## only: Rust counts, this words it.
##
## Rust methods called: get_waiting_dead(), get_garbage_overview(), get_burial_warnings(),
## get_growth_overview()
extends Node

const DriveTaxi := preload("res://scripts/tools/drive_taxi.gd")

## The rows changed.
signal changed

const KINDS: Array[String] = ["dead", "bins", "graves", "lots"]
const ASK_OPEN_S := 1.0
# Bins count from so many days on, as the signs over the buildings do.
const BINS_DAYS := 2
const MOST_DEAD := 20
const MOST_STREETS := 1000

var simulation_node: Node
## Whether somebody looks.
var is_watched := false:
	set(value):
		if value and not is_watched:
			_wait_s = 0.0
		is_watched = value
## What there is: `kind`, `title`, `detail`, and `at`, the place, where it has one.
var rows: Array[Dictionary] = []

var _wait_s := 0.0
var _found := {}


func _process(delta: float) -> void:
	_wait_s -= delta
	if _wait_s <= 0.0 and is_watched and simulation_node != null:
		_wait_s = ASK_OPEN_S
		ask()


## Another city is loaded.
func forget_city() -> void:
	_found.clear()
	_wait_s = 0.0
	_list()


## Reads everything now. What cannot be told now stays as it was.
func ask() -> void:
	# From one point always, so that the order stays as the camera moves.
	var dead: Variant = simulation_node.get_waiting_dead(Vector3.ZERO, MOST_DEAD)
	if dead is Dictionary:
		_found["dead"] = dead_row(dead["dead"])
	var garbage: Variant = simulation_node.get_garbage_overview(MOST_STREETS)
	if garbage is Dictionary:
		_found["bins"] = bins_row(garbage["streets"])
	_found["graves"] = graves_row(simulation_node.get_burial_warnings())
	_found["lots"] = lots_row(simulation_node.get_growth_overview())
	_list()


func _list() -> void:
	var list: Array[Dictionary] = []
	for kind in KINDS:
		if not _found.get(kind, {}).is_empty():
			list.append(_found[kind])
	if list != rows:
		rows = list
		changed.emit()


## Those who died and wait: the first by name, all of them in the second line.
static func dead_row(dead: Array) -> Dictionary:
	if dead.is_empty():
		return {}
	var home: Dictionary = dead[0]["home"]
	var who := DriveTaxi.name_of(home["id"], int(home["id"]) % 4)
	return {"kind": "dead", "title": who + " has died", "at": home["stop"], "dead": dead[0],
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


static func lots_row(growth: Dictionary) -> Dictionary:
	var figures: Dictionary = growth.get("residential", {}).get("figures", {})
	var wanted := int(figures.get("housing_needed", 0))
	# Without `free_lots` nothing has been assessed yet.
	if wanted == 0 or int(figures.get("free_lots", 1)) > 0:
		return {}
	return {"kind": "lots", "title": "No free lots for homes", "detail": "%d home%s wanted" % [wanted, "" if wanted == 1 else "s"]}
