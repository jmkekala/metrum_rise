# SPDX-License-Identifier: GPL-3.0-or-later

## The city's people round the player (docs/vehicles.md "People react"): who steps aside, who stumbles or
## falls, that nobody falls before a car, and that all are handed back to the crowd.
extends SceneTree

const CityPeople := preload("res://scripts/tools/city_people.gd")
const DriveObstacles := preload("res://scripts/tools/drive_obstacles.gd")
const STEP := 1.0 / 60.0
# By their look: one who sees where they go, and one deep in thought.
const AWAKE := 0.5
const DREAMS := 0.00001

var failures := 0


class City extends Node:
	var rows := PackedFloat32Array()
	func nearest_agent_rows(_buffers: Dictionary, _at: Vector3, _reach: float, _most: int) -> PackedFloat32Array: return rows
	func get_surface_below(_at: Vector2, _y: float) -> float: return 0.0

	# Somebody at `z`, facing the way of +Z or -Z.
	func put(z: float, facing: float, look: float, bucket := 0) -> void:
		rows = PackedFloat32Array([facing, 0, 0, 0, 0, 1, 0, 0, 0, 0, facing, z, 0.2, look, 0, 0, bucket])


class Open extends DriveObstacles:
	func hit(_at: Vector2, _radius: float, _y: float, _signs := true, _on_steps := false) -> Dictionary: return {}


class Crowd extends Node:
	const CROWD_DIR := ""
	const CROWD_FIGURES := ["man_jacket", "man_hoodie", "woman_coat", "woman_skirt"]
	var walker_buffers := {}
	var walker_mmis := {}
	var bicycle_mmis := {}
	var umbrella_mmis := {}
	func _init() -> void:
		for bucket in 20:
			var node := MultiMeshInstance3D.new()
			node.multimesh = MultiMesh.new()
			node.multimesh.mesh = BoxMesh.new()
			var material := ShaderMaterial.new()
			material.shader = Shader.new()
			material.shader.code = "shader_type spatial;"
			node.material_override = material
			add_child(node)
			walker_mmis[bucket] = node
	func _load_vat(_path: String) -> Texture2D: return PlaceholderTexture2D.new()


func _initialize() -> void:
	_run.call_deferred()


func _check(what: String, ok: bool) -> void:
	if not ok:
		failures += 1
		printerr("FAIL ", what)


# The player comes along -Z from 6 m or 2 s away at `mps`, over whoever is there, and on. Returns the clips
# played, how hard they were run into and how far they were from their way at most.
func _pass_by(people: CityPeople, mover: CityPeople.Mover, mps: float, half: Vector2) -> Dictionary:
	var out := {"clips": [], "struck": 0.0, "off": 0.0}
	var hit := func(hard: float, _way: Vector2) -> void: out.struck = maxf(out.struck, hard)
	people.struck.connect(hit)
	var at := Vector3(0.0, 0.0, maxf(6.0, mps * 2.0) + half.x)
	for i in int(12.0 / STEP):
		people.advance(STEP, mover, at, 0.0, Vector2(0.0, -mps), half)
		at.z -= mps * STEP
		for person: CityPeople.Person in people._met.values():
			if person.clip.x >= 0.0 and person.clip not in out.clips:
				out.clips.append(person.clip)
			out.off = maxf(out.off, person.at.distance_to(person.home))
	people.struck.disconnect(hit)
	_check("handed back", people._met.is_empty() and people._told == [CityPeople.HIDDEN, CityPeople.HIDDEN])
	return out


func _run() -> void:
	var city := City.new()
	var crowd := Crowd.new()
	root.add_child(city)
	root.add_child(crowd)
	var people := CityPeople.new(city, Open.new())
	root.add_child(people)
	for i in 4:
		people.prepare_clips(crowd)
	var person := Vector2.ONE * CityPeople.FOOT_RADIUS_M
	var car := Vector2(2.3, 0.9)

	city.put(0.0, 1.0, AWAKE)
	var met := _pass_by(people, CityPeople.Mover.FOOT, 1.5, person)
	_check("somebody who sees a walker steps aside", met.struck == 0.0 and met.clips.is_empty() and met.off > 0.2)
	met = _pass_by(people, CityPeople.Mover.SCOOTER, 6.0, CityPeople.SCOOTER_HALF_M)
	_check("and hurries out of a scooter's way", met.struck == 0.0 and met.clips.is_empty() and met.off > 0.4)
	met = _pass_by(people, CityPeople.Mover.CAR, 6.0, car)
	_check("and a car's", met.struck == 0.0 and met.clips.is_empty() and met.off > 0.8)
	met = _pass_by(people, CityPeople.Mover.CAR, 14.0, car)
	_check("even a fast one's", met.struck == 0.0 and met.clips.is_empty())

	# Somebody walking towards the car, or across its way, stays aside until it has passed.
	for turned: float in [0.0, 0.5, 1.2]:
		var at := Vector3(0.0, 0.0, 16.0)
		var way := Vector2(sin(turned), cos(turned))
		var jumped := false
		var nearest := INF
		for i in int(9.0 / STEP):
			var here := way * i * STEP * 1.4
			city.rows = PackedFloat32Array([way.y, 0, way.x, here.x, 0, 1, 0, 0, -way.x, 0, way.y, here.y, 0.2, AWAKE, 0, 0, 0])
			people.advance(STEP, CityPeople.Mover.CAR, at, 0.0, Vector2(0.0, -7.0), car)
			at.z -= 7.0 * STEP
			for walker: CityPeople.Person in people._met.values():
				jumped = jumped or walker.clip.x >= 0.0
				nearest = minf(nearest, ((Vector2(walker.at.x, walker.at.z) - Vector2(at.x, at.z)).abs() - Vector2(car.y, car.x)).max(Vector2.ZERO).length())
		print("walking at %.1f to a car: %.2f m clear" % [turned, nearest])
		_check("steps aside in good time, turned %.1f" % turned, not jumped and nearest > 0.5 and people._met.is_empty())

	city.put(0.0, -1.0, DREAMS)
	met = _pass_by(people, CityPeople.Mover.SCOOTER, 6.0, CityPeople.SCOOTER_HALF_M)
	_check("one deep in thought falls", met.struck > 5.0 and CityPeople.FALL_FORWARD in met.clips)
	met = _pass_by(people, CityPeople.Mover.SCOOTER, 2.5, CityPeople.SCOOTER_HALF_M)
	_check("and only stumbles when it is slow", CityPeople.STUMBLE in met.clips and CityPeople.FALL_FORWARD not in met.clips)
	met = _pass_by(people, CityPeople.Mover.CAR, 14.0, car)
	_check("and jumps from a car heard late", met.struck == 0.0 and CityPeople.JUMP in met.clips)
	for mps: float in [5.0, 15.0, 40.0]:
		met = _pass_by(people, CityPeople.Mover.CAR, mps, car)
		_check("nobody falls before a car at %d m/s" % mps,
			CityPeople.FALL_FORWARD not in met.clips and CityPeople.FALL_BACK not in met.clips)

	city.put(0.0, -1.0, DREAMS, 13)
	met = _pass_by(people, CityPeople.Mover.SCOOTER, 6.0, CityPeople.SCOOTER_HALF_M)
	_check("somebody riding stays on", met.struck > 5.0 and met.clips.is_empty())

	# They walk round a player who stands in their way.
	var nearest := INF
	for i in int(8.0 / STEP):
		city.put(-4.0 + i * STEP * 1.4, 1.0, AWAKE)
		people.advance(STEP, CityPeople.Mover.SCOOTER, Vector3.ZERO, 0.0, Vector2.ZERO, CityPeople.SCOOTER_HALF_M)
		for walker: CityPeople.Person in people._met.values():
			var off := Vector2(walker.at.x, walker.at.z).abs() - Vector2(CityPeople.SCOOTER_HALF_M.y, CityPeople.SCOOTER_HALF_M.x)
			nearest = minf(nearest, off.max(Vector2.ZERO).length())
	_check("round somebody who stands there", nearest > CityPeople.RADIUS_M - 0.02 and is_finite(nearest) and people._met.is_empty())

	# A car left across their way: they stop before it, say something and go round it, in the car and out of it.
	for mover: CityPeople.Mover in [CityPeople.Mover.CAR, CityPeople.Mover.FOOT]:
		for turned: float in [0.0, 0.35, PI / 2.0]:
			var ahead := Vector2(-sin(turned), -cos(turned))
			people.standing = [PackedVector2Array([Vector2.ZERO, ahead * car.x, ahead.orthogonal() * car.y])]
			var player := Vector3.ZERO if mover == CityPeople.Mover.CAR else Vector3(6.0, 0.0, 0.0)
			nearest = INF
			var stood := 0.0
			var said := false
			var fastest := 0.0
			for i in int(22.0 / STEP):
				city.put(-6.0 + i * STEP * 1.4, 1.0, AWAKE)
				var before: Dictionary[float, Vector3] = {}
				for walker: CityPeople.Person in people._met.values():
					before[walker.look] = walker.at
				people.advance(STEP, mover, player, turned, Vector2.ZERO, car if mover == CityPeople.Mover.CAR else person)
				for walker: CityPeople.Person in people._met.values():
					var off := CityPeople._in_box(people.standing[0], Vector2(walker.at.x, walker.at.z)).abs() - car
					nearest = minf(nearest, off.max(Vector2.ZERO).length())
					said = said or walker.clip == CityPeople.GESTURE
					if before.has(walker.look):
						var pace: float = before[walker.look].distance_to(walker.at) / STEP
						fastest = maxf(fastest, pace)
						stood += STEP if pace < 0.05 else 0.0
			var name := "mover %d, turned %.2f: %.2f m, stood %.1f s, %.1f m/s, said %s" % [mover, turned, nearest, stood, fastest, said]
			print(name)
			_check("clear of the car, " + name, nearest > CityPeople.RADIUS_M and is_finite(nearest))
			_check("a stop and a look, " + name, stood > 0.3 and stood < 4.0 and fastest < 3.2)
			_check("handed back, " + name, people._met.is_empty())
	people.standing.clear()

	city.put(30.0, 1.0, AWAKE)
	people.advance(STEP, CityPeople.Mover.FOOT, Vector3.ZERO, 0.0, Vector2(0.0, -5.0), person)
	_check("nobody behind the player is met", people._met.is_empty())
	print("city_people_test: ", "OK" if failures == 0 else "%d failures" % failures)
	quit(mini(failures, 1))
