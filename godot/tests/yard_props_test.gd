# SPDX-License-Identifier: GPL-3.0-or-later

## The yard props through the fence renderer's bridge (`PARCEL-13` round P13x, docs/parcels.md
## 21.33): with only the yard props' test pack loaded the parked renderer makes the lot node, which
## registers each prop's tiers in both its colours through `WindowMaterials.create` (the bands
## contiguous from 0 to the prop's far cut, the trampoline's net with its cutout's facts), and the
## stream node draws a payload's prop rows (codes 16 to 19, a variant each) once in each tier of
## their prop and colour; a pack load without them frees the node and every slot. The swing, given a
## lamp for the test, joins the scene's street lights as a kind of its own (`PARCEL-94`). The props
## are solid for the driven car, also beside a building's own lamp, a piece without a model.
extends SceneTree

const ParkedRenderer := preload("res://scripts/renderers/parked_cars.gd")
const FenceTest := preload("res://tests/lot_fence_test.gd")
const StreetLights := preload("res://scripts/renderers/street_lights.gd")
const DriveObstacles := preload("res://scripts/tools/drive_obstacles.gd")
const BASE := 16
const FENCE_TIERS := 4
var _failures := 0

# The lot rows and pieces of a city, as the driven car's obstacles ask for them.
class StubCity extends Node:
	var pieces := []
	var chunks := []
	func get_lot_fence_catalogue() -> Dictionary:
		return {"pieces": pieces}
	func get_lot_fences(_epoch: int, _revision: int) -> Dictionary:
		return {"chunks": chunks}

func _initialize() -> void:
	call_deferred("_run")

func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures += 1
		push_error(message)

# A prop's row (`lot_fences.rs` `yard_rows`): unturned at `x` metres, its code and variant.
func _row(code: int, variant: int, x: float) -> PackedFloat32Array:
	return PackedFloat32Array([1, 0, 0, x, 0, 1, 0, 0, 0, 0, 1, 10, code, variant, 0, 0])

func _run() -> void:
	var sim := SimulationNode.new()
	sim.name = "SimulationNode"
	root.add_child(sim)
	_expect(sim.create_blank_world(256.0, 256.0, 2.0, 0.0), "isolated world")
	sim.set_simulation_speed(0.0)
	var stream := StreamNode.new()
	stream.name = "StreamNode"
	root.add_child(stream)
	var parked: Node3D = ParkedRenderer.new()
	parked.name = "ParkedCars"
	root.add_child(parked)
	var lights: Node3D = StreetLights.new()
	root.add_child(lights)
	await process_frame
	var mods := ProjectSettings.globalize_path("user://yard-mods")
	FenceTest._copy_dir(ProjectSettings.globalize_path("res://tests/mods/yard-props"), mods.path_join("yard-props"))
	var swing := mods.path_join("yard-props/assets/prop.yard.pihakeinu/asset.toml")
	var text := FileAccess.get_file_as_string(swing)
	FileAccess.open(swing, FileAccess.WRITE).store_string(
		text.replace("front = false", "front = false\nlamp = { height_m = 2.0, offset_m = 0.5, count = 2 }"))
	var warnings: String = sim.load_asset_packs(mods, PackedStringArray(["yard-props"]))
	_expect(warnings.is_empty(), "the yard pack loads: " + warnings)
	var catalogue: Dictionary = sim.get_lot_fence_catalogue()
	var pieces: Array = catalogue["pieces"]
	var codes := []
	for piece: Dictionary in pieces:
		codes.append(int(piece["code"]))
	_expect(codes == [16, 17, 18, 19], "the four props by code: %s" % [codes])
	parked.follow_vehicle_catalogue(-1)
	var node: Node3D = parked.fences()
	_expect(node != null, "the lot node with yard props alone")
	if node == null:
		quit(1)
		return
	var lamps := pieces.map(func(piece: Dictionary) -> int: return (piece["lamp"] as PackedFloat32Array).size())
	_expect(lamps == [0, 0, 3, 0], "the swing alone a lamp: %s" % [lamps])
	var book: StreetLightBook = lights.get("_book")
	_expect(book.lot_ranges() == PackedFloat32Array([22.0]), "its kind in the street lights' book: %s" % book.lot_ranges())
	# grill shelter and playhouse three tiers, swing and trampoline two, both colours each
	var tiers := [3, 3, 2, 2]
	_expect(node._meshes.size() == 2 * (3 + 3 + 2 + 2), "every tier in both colours: %d" % node._meshes.size())
	var at := 0
	for p in pieces.size():
		var reach := 0.0
		for tier in tiers[p]:
			# both colours registered last-first: the default's mesh closes each tier's pair
			var mesh: Mesh = node._meshes[at + 1]
			var second: Mesh = node._meshes[at]
			at += 2
			for surface in mesh.get_surface_count():
				var material := mesh.surface_get_material(surface) as ShaderMaterial
				_expect(material != null, "a prop surface draws through the window shader")
				if material == null:
					continue
				var code := String(material.shader.code)
				var band: Vector2 = material.get_shader_parameter("tier_band_m")
				_expect(band.x == reach, "prop %d tier %d starts where the last ended: %s" % [p, tier, band])
				if code.contains("#define WINDOW_SCREEN_DOOR"):
					_expect(p == 3, "only the trampoline's net is a cutout")
				if surface == mesh.get_surface_count() - 1:
					reach = band.y
			_expect(second != mesh, "the second colour its own mesh")
		_expect(reach == float(pieces[p]["end"]) and reach > 1000.0, "prop %d ends at its far cut: %s" % [p, reach])
	# A payload: each prop once in each colour.
	var rows := PackedFloat32Array()
	for p in 4:
		for variant in 2:
			rows.append_array(_row(BASE + p, variant, 4.0 * p + variant))
	var payload := {"epoch": 1, "revision": 1, "full": true, "chunks": [{"chunk": Vector2i(0, 0), "rows": rows}]}
	_expect(stream.apply_lot_fences(payload), "the payload installs")
	# The driven car's obstacles: a lamp without a model of its own before the props hides none.
	var city := StubCity.new()
	city.pieces = [{"code": 1024, "lods": PackedStringArray()}] + pieces
	city.chunks = payload["chunks"]
	var obstacles := DriveObstacles.new()
	obstacles.forget(city, self)
	_expect(obstacles._fence_boxes.size() == 4 and obstacles._fence_rows.size() == 1,
		"the props stand in a driven car's way: %d boxes, %d chunks" % [obstacles._fence_boxes.size(), obstacles._fence_rows.size()])
	city.free()
	var drawn := {}
	for item: Dictionary in stream.get_lot_fence_drawn():
		var bucket := int(item.bucket)
		var key := "%d|%d" % [bucket / FENCE_TIERS, bucket % FENCE_TIERS]
		drawn[key] = int(drawn.get(key, 0)) + int(item.count)
	for p in 4:
		for variant in 2:
			for tier in tiers[p]:
				var key := "%d|%d" % [(BASE + p) * 4 + variant, tier]
				_expect(int(drawn.get(key, 0)) == 1, "prop %d colour %d draws once in tier %d: %s" % [p, variant, tier, drawn])
	_expect(drawn.size() == 2 * (3 + 3 + 2 + 2), "no other bucket drawn: %s" % drawn)
	# The simulation's own rows: none on a world without houses.
	var empty: Dictionary = sim.get_lot_fences(-1, 0)
	_expect(empty.is_empty() or (empty.get("chunks", []) as Array).is_empty(), "no rows without houses: %s" % empty)
	warnings = sim.load_asset_packs(mods, PackedStringArray(["no-pack"]))
	parked.follow_vehicle_catalogue(-1)
	_expect(parked.fences() == null, "the node goes with the props")
	_expect(book.lot_ranges().is_empty(), "and its lamps' kinds")
	lights.free()
	var census: Dictionary = stream.get_draw_census("fences")
	_expect((census.get("count", PackedInt32Array()) as PackedInt32Array).is_empty(), "no slot left: %s" % census)
	parked.free()
	stream.free()
	sim.queue_free()
	await process_frame
	quit(0 if _failures == 0 else 1)
