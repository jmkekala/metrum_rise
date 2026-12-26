# SPDX-License-Identifier: GPL-3.0-or-later

## The helper of the city's own garbage truck nearest to the view (docs/traffic.md "Service
## vehicles"): where such a truck stands at full bins, they fetch and empty them as beside the player's
## (garbage_round.gd), and the truck waits for them. Out of sight the bins are emptied without.
## drive_mode.gd owns it.
##
## Rust methods called: get_service_vehicles(), hold_service_vehicle()
extends Node3D

const DriveObstacles := preload("res://scripts/tools/drive_obstacles.gd")
const Facts := preload("res://scripts/tools/garbage_facts.gd")
const GarbageBins := preload("res://scripts/renderers/garbage_bins.gd")
const GarbageRound := preload("res://scripts/tools/garbage_round.gd")
const TaxiSeat := preload("res://scripts/tools/taxi_seat.gd")

# How near a truck gets a helper, and how far off one is given up.
const NEAR_M := 90.0
const FAR_M := 130.0
const LOOK_S := 0.3
# Longer than this no truck is kept.
const MOST_S := 90.0
const COLLECTS := 1
const WORKS := 2

var _simulation: Node
var _bins: GarbageBins
var _round: GarbageRound
var _seat := TaxiSeat.new()
var _id := -1
var _truck := Transform3D.IDENTITY
var _look_s := 0.0
var _worked_s := 0.0


func _init(simulation: Node, bins: GarbageBins) -> void:
	name = "CityGarbage"
	_simulation = simulation
	_bins = bins


## O(service vehicles) a few times a second, and the helper's step.
func advance(delta: float, eye: Vector3) -> void:
	_look_s -= delta
	if _look_s <= 0.0:
		_look_s = LOOK_S
		_look(eye)
	if _id < 0:
		return
	_worked_s += delta
	_seat.draw(_truck)
	_round.advance(delta, _truck, 0.0)


## Everything where it belongs, and nobody out.
func clear() -> void:
	if _round != null:
		_round.clear()
	_id = -1


func _look(eye: Vector3) -> void:
	if not _simulation.has_method("get_service_vehicles"):
		return
	var rows: Variant = _simulation.get_service_vehicles()
	if rows is bool:
		return
	var nearest := FAR_M if _id >= 0 else NEAR_M
	var found := -1
	for i in range(0, rows.size(), 8):
		if int(rows[i + 1]) != COLLECTS or int(rows[i + 7]) & WORKS == 0:
			continue
		var far := eye.distance_to(Vector3(rows[i + 2], rows[i + 3], rows[i + 4]))
		if int(rows[i]) == _id and far < FAR_M:
			found = i
			break
		if _id < 0 and far < nearest:
			nearest = far
			found = i
	if found < 0:
		clear()
		return
	if _id < 0:
		if _round == null:
			_seat.hinges = Facts.CAB_HINGES
			_round = GarbageRound.new(_simulation, _bins, _seat, Callable(), Callable())
			_round.is_city = true
			_round.obstacles = DriveObstacles.new()
			add_child(_round)
		# Hedges, cars and houses may have changed since the last stop.
		_round.obstacles.forget(_simulation, get_tree())
		_worked_s = 0.0
		_id = int(rows[found])
	_truck = Transform3D(Basis(Vector3.UP, rows[found + 5]), Vector3(rows[found + 2], rows[found + 3], rows[found + 4]))
	if _worked_s < MOST_S and (_worked_s < 1.5 or _round.step != GarbageRound.Step.IN_CAB):
		_simulation.hold_service_vehicle(_id)
