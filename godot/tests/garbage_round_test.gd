# SPDX-License-Identifier: GPL-3.0-or-later

## Collecting garbage (docs/vehicles.md "Garbage collection"): every full bin beside the truck is fetched,
## tipped and put back where it stood, nobody walks through the truck, it stands still while a bin hangs on
## it, one pushed off finds its helper in the cab again, one that waits is let go soon, and a full one is emptied at the station.
extends SceneTree

const DriveObstacles := preload("res://scripts/tools/drive_obstacles.gd")
const Facts := preload("res://scripts/tools/garbage_facts.gd")
const GarbageBins := preload("res://scripts/renderers/garbage_bins.gd")
const GarbageRound := preload("res://scripts/tools/garbage_round.gd")
const TaxiSeat := preload("res://scripts/tools/taxi_seat.gd")
const STEP := 1.0 / 30.0

var failures := 0


class City extends Node:
	var places: Array[Dictionary] = []
	var emptied: Array[Array] = []
	var held := {}
	func hold_garbage_bin(key: int, place: int, taken: bool) -> void:
		if taken:
			held[[key, place]] = true
		else:
			held.erase([key, place])
	func get_surface_below(_at: Vector2, _from_y: float) -> float: return 0.0
	func get_camera_water_surface_at(_at: Vector2) -> float: return -INF
	func empty_garbage_bin(key: int, place: int) -> bool:
		emptied.append([key, place])
		return true
	func get_full_bins(_near: Vector3, _radius: float, _most: int) -> Array[Dictionary]:
		var left: Array[Dictionary] = []
		for place in places:
			var rows := PackedFloat32Array()
			for i in range(0, place["bins"].size(), 8):
				if not emptied.has([place["key"], int(place["bins"][i + 5])]):
					rows.append_array(place["bins"].slice(i, i + 8))
			if not rows.is_empty():
				var copy := place.duplicate()
				copy["bins"] = rows
				left.append(copy)
		return left


class DrawCity extends City:
	func get_garbage_bins(_corner: Vector2, _side: float) -> bool: return false


class Clear extends DriveObstacles:
	func read_round(_at: Vector2, _reach: float) -> bool: return true
	func roof_below(_from: Vector3) -> float: return -INF
	func hit(_at: Vector2, _radius: float, _y: float, _signs := true, _on_steps := false) -> Dictionary: return {}


# A hedge along x = 5 with the bin's front right against it.
class Hedge extends Clear:
	func hit(at: Vector2, radius: float, _y: float, _signs := true, _on_steps := false) -> Dictionary:
		if absf(at.x - 5.0) >= 0.3 + radius or absf(at.y - 4.0) > 4.0:
			return {}
		return {"shape": Shape.new(), "normal": Vector2.LEFT, "depth": 0.1}


func _initialize() -> void:
	call_deferred("_run")


func expect(value: bool, message: String) -> void:
	if not value:
		failures += 1
		push_error("garbage_round_test: " + message)


func _run() -> void:
	_test_bins()
	_test_hedge()
	_test_shed()
	_test_leaves()
	_test_called()
	_test_station()
	_test_sacks()
	var fallen := _place(7, [6, 0, 5, 0, 0, 0, 0, 1])
	fallen["falls"] = {0: Vector4(5, 0, 4, PI)}
	var cleanup := _round([fallen])
	_serve(cleanup)
	expect(cleanup.cargo == 1 and cleanup.bins._view.taken_count() == 0, "a fallen bin is emptied and returned")
	expect(cleanup.simulation_node.held.is_empty(), "the helper releases the bin")
	cleanup.queue_free()
	print("garbage_round_test: %s" % ("PASS" if failures == 0 else "FAIL"))
	quit(mini(failures, 1))


func _round(places: Array[Dictionary]) -> GarbageRound:
	var city := City.new()
	city.places = places
	var seat := TaxiSeat.new()
	seat.hinges = Vector4(0.0, 0.0, 1.25, -3.6)
	var bins := GarbageBins.new(city)
	var bay := func(_colour: Color) -> MeshInstance3D:
		var mark := MeshInstance3D.new()
		bins.add_child(mark)
		return mark
	var lay := func(_bay: MeshInstance3D, _at: Vector3, _ahead: Vector3) -> void: pass
	var round_ := GarbageRound.new(city, bins, seat, bay, lay)
	round_.obstacles = Clear.new()
	round_.add_child(city)
	round_.add_child(bins)
	root.add_child(round_)
	return round_


func _place(key: int, bins: Array, shed := Vector4.INF) -> Dictionary:
	return {"key": key, "kerb": Vector3(4.0, 0.0, 0.0), "stop": Vector3(1.0, 0.0, 0.0), "shed": shed.is_finite(),
		"shed_at": shed if shed.is_finite() else Vector4.ZERO, "bins": PackedFloat32Array(bins)}


# Runs until the helper is in the cab again; the seconds it took.
func _serve(round_: GarbageRound, van := Transform3D.IDENTITY) -> float:
	var took := 0.0
	var clear := true
	var steady := true
	var was := Vector3.INF
	var began := false
	while took < 200.0 and not (began and round_.step == GarbageRound.Step.IN_CAB):
		round_.advance(STEP, van, 0.0)
		round_.seat.draw(van)
		took += STEP
		began = began or round_.step != GarbageRound.Step.IN_CAB
		if round_.seat.is_inside() or round_.step == GarbageRound.Step.IN_CAB:
			was = Vector3.INF
			continue
		var at := van.affine_inverse() * round_._helper.at
		clear = clear and not (absf(at.x) < 1.2 and absf(at.z) < 3.9)
		steady = steady and (was == Vector3.INF or was.distance_to(round_._helper.at) < 0.25)
		was = round_._helper.at
	expect(clear, "nobody walks through the truck")
	expect(steady, "nobody jumps")
	return took


func _test_bins() -> void:
	var round_ := _round([_place(1, [6.0, 0.0, 4.0, -PI / 2, 0, 0, 2, 2, 6.0, 0.0, 4.8, -PI / 2, 1, 1, 0, 1]),
		_place(2, [-7.0, 0.0, -3.0, PI / 2, 2, 0, 0, 4]), _place(3, [60.0, 0.0, 0.0, 0.0, 0, 0, 0, 1])])
	var took := _serve(round_)
	expect(round_.cargo == 7, "two small bins, one with sacks beside it, and a big one: %d" % round_.cargo)
	expect((round_.get_child(0) as City).emptied.size() == 3, "the simulation is told of each")
	expect(took < 75.0, "it takes %.0f s" % took)
	expect(round_._held.is_empty() and round_.bins._view.taken_count() == 0, "every bin stands in its place")
	expect(round_.lifter == 0.0, "the lifter is down")
	print("two trips took %.1f s" % took)
	round_.queue_free()


func _test_hedge() -> void:
	var round_ := _round([_place(9, [5.95, 0.0, 4.0, -PI / 2, 0, 0, 0, 1])])
	round_.obstacles = Hedge.new()
	_serve(round_)
	expect(round_.cargo == 1, "a bin with its front in the hedge is taken from the side")
	round_.queue_free()


func _test_shed() -> void:
	var shed := Vector4(10.0, 0.0, 6.0, -PI / 2)
	var frame := Transform3D(Basis(Vector3.UP, shed.w), Vector3(shed.x, shed.y, shed.z))
	var rows := []
	for i in 3:
		var at := frame * Vector3(1.27, 0.03, 1.45 - 1.55 * i)
		rows.append_array([at.x, at.y, at.z, shed.w - PI / 2, 2, i, 0, 4])
	var small := frame * Vector3(-1.28, 0.03, 0.0)
	rows.append_array([small.x, small.y, small.z, shed.w + PI / 2, 1, 3, 0, 1])
	var round_ := _round([_place(4, rows, shed)])
	var took := _serve(round_)
	expect(round_.cargo == 13, "two trips count for the whole shed: %d" % round_.cargo)
	expect(round_._shed == null and round_.bins._view.taken_count() == 0, "its door is shut and the bins are in it")
	print("the shed took %.1f s" % took)
	round_.queue_free()


func _test_leaves() -> void:
	var round_ := _round([_place(1, [6.0, 0.0, 9.0, -PI / 2, 0, 0, 0, 1])])
	var van := Transform3D.IDENTITY
	var time := 0.0
	while round_.step != GarbageRound.Step.TO_LIFT and time < 60.0:
		round_.advance(STEP, van, 0.0)
		round_.seat.draw(van)
		time += STEP
	expect(round_.step == GarbageRound.Step.TO_LIFT and round_.holds_still(), "the truck waits for the helper")
	for i in 200:
		van.origin.z -= 10.0 * STEP
		round_.advance(STEP, van, 10.0)
		round_.seat.draw(van)
	expect(round_._held.is_empty() and round_.bins._view.taken_count() == 0 and round_.cargo == 0, "the bin stands where it was, still full")
	expect(round_.step == GarbageRound.Step.IN_CAB, "the helper is in the cab again")
	round_.queue_free()


# The driver steps on it: the bin in hand is emptied, the next one is left, and the truck may go.
func _test_called() -> void:
	var round_ := _round([_place(1, [6.0, 0.0, 4.0, -PI / 2, 2, 0, 0, 4]), _place(2, [-7.0, 0.0, -3.0, PI / 2, 2, 0, 0, 4])])
	var lines: Array[String] = []
	round_.told.connect(func(line: String) -> void: lines.append(line))
	for i in 1200:
		round_.advance(STEP, Transform3D.IDENTITY, 0.0)
		round_.seat.draw(Transform3D.IDENTITY)
		if round_.step == GarbageRound.Step.TO_LIFT:
			round_.call_back()
	expect(round_.cargo == 4 and lines.size() == 1, "one bin, and it says why once: %d, %s" % [round_.cargo, lines])
	expect(round_.step == GarbageRound.Step.IN_CAB and not round_.holds_still(), "the truck may go")
	round_.queue_free()


func _test_station() -> void:
	var round_ := _round([])
	var paid := [0]
	round_.emptied.connect(func(load_size: int) -> void: paid[0] += load_size)
	round_.cargo = 40
	round_.tip_at = Vector3(1.0, 0.0, 2.0)
	round_.tip_nose = Vector3.BACK
	for i in 90:
		round_.advance(STEP, Transform3D.IDENTITY, 0.0)
	expect(not round_.holds_still(), "nothing comes out with the nose the wrong way")
	round_.tip_nose = Vector3.FORWARD
	var highest := 0.0
	var time := 0.0
	while paid[0] == 0 and time < 30.0:
		round_.advance(STEP, Transform3D.IDENTITY, 0.0)
		highest = maxf(highest, round_.tailgate)
		time += STEP
	expect(paid[0] == 40 and round_.cargo == 0, "the whole load is paid once")
	expect(highest > 1.4 and round_.tailgate == 0.0 and not round_.holds_still(), "the tailgate goes up and comes down")
	round_.queue_free()


# Sacks lie before an overfull bin and go with it; those of bins in a shed lie outside it, three at most.
func _test_sacks() -> void:
	var city := DrawCity.new()
	var bins := GarbageBins.new(city)
	root.add_child(bins)
	bins.set_process(false)
	var rows := PackedFloat32Array([5, 0, 5, 0, 0, 2, 6, 0, 5, 0, 1, 0,
		30, 0, 30, 0, 3, 0, 31.2, 0, 31.4, 0, 2, 2, 31.2, 0, 29.9, 0, 2, 3])
	var answer := {"bins": rows, "ids": PackedInt64Array([1,0,1,1,2,0,2,1,2,2]), "falls": {}, "litter": {}}
	bins._view.put(Vector2i.ZERO, answer, 0)
	bins._draw(Vector3.ZERO)
	expect(_count(bins, 0) == 2 and _count(bins, 16) == 3, "two near sacks and three distant ones at a shed")
	bins.clear_sacks(Vector3(5, 0, 5))
	bins._draw(Vector3.ZERO)
	expect(_count(bins, 0) == 0 and _count(bins, 16) == 3, "an emptied bin has none")
	var home := Vector3(5, 0, 5)
	answer["falls"] = {home: Vector4(5, 0, 7, 0)}
	answer["litter"] = {home: PackedFloat32Array([5, 0, 9, 0, 4, 6, 0, 9, 0, 5])}
	bins._view.put(Vector2i.ZERO, answer, 0)
	bins._draw(Vector3.ZERO)
	expect(bins._drawn[GarbageBins.DOWN].multimesh.instance_count == 1, "the fallen bin is drawn")
	expect(bins._drawn[PIECES + 4].visible and bins._drawn[PIECES + 5].visible, "torn sack and paper are drawn")
	bins._draw(Vector3(0, 0, 500))
	expect(not bins._drawn[PIECES + 4].visible and not bins._drawn[PIECES + 5].visible, "nothing beyond the bins")
	bins.clear_sacks(home)
	bins._draw(Vector3.ZERO)
	expect(not bins._drawn[GarbageBins.DOWN].visible and not bins._drawn[PIECES + 5].visible, "cleanup removes the spill")
	bins.free()
	city.free()


# The first draw of the pieces of litter, after the bins standing and lying.
const PIECES := GarbageBins.DOWN + 2 * GarbageBins.Kind.SHED


func _count(bins: GarbageBins, start: int) -> int:
	var total := 0
	for i in range(start, start + 5):
		total += bins._drawn[PIECES + i].multimesh.instance_count
	return total
