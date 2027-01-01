# SPDX-License-Identifier: GPL-3.0-or-later

## The biome map's bridge (`VEG-53`): a created world has a resolved map at a fresh revision,
## `get_biome_at` names its classes, `get_biome_debug_map` carries one class byte per terrain
## sample with texel-centred bounds, `get_biome_patch` gives native floor weights,
## `get_biome_grid` probes land cover texels, and the terrain debug view `biome` (15) uploads it and turning the view off
## releases it. The biome brush (`paint_biome`) changes the texels inside its disc and none outside,
## moves the edit and patch generations at once and the revision when the stroke ends, refuses
## with its reason, and the debug view follows a stamp. And the forest floor's chunks come over the
## bridge (`RENDER-151`): none before a catalogue that fits, then a near and a far one from the
## background, whose duff has the vertex format and the shader that the menu compiled.
extends SceneTree

const WORLD_M := 1024.0
const CELL_M := 8.0
const TerrainBiomeDebug := preload("res://scripts/renderers/terrain_biome_debug.gd")
const UnderstoryFloor := preload("res://scripts/renderers/understory_floor.gd")
const PipelineInventory := preload("res://scripts/benchmarks/pipeline_inventory.gd")

var _failures := 0

func _initialize() -> void:
	call_deferred("_run")

func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures += 1
		push_error(message)

func _run() -> void:
	var simulation := SimulationNode.new()
	root.add_child(simulation)
	var before := simulation.get_biome_map_revision()
	_expect(simulation.create_blank_world(WORLD_M, WORLD_M, CELL_M, 0.0), "the world must be created")
	_expect(simulation.get_biome_map_revision() > before, "a created world must resolve a new map")

	var probe: Dictionary = simulation.get_biome_at(10.0, -20.0)
	for key in ["primary", "secondary", "primary_name", "secondary_name", "blend"]:
		_expect(probe.has(key), "get_biome_at must carry %s" % key)
	# A flat world without biome data is forest or meadow, wherever the stands fall.
	_expect(str(probe.get("primary_name", "")) in ["mesic_forest", "meadow"],
		"a flat blank world is forest or meadow, got %s" % probe.get("primary_name"))
	_expect(float(probe.get("blend", -1.0)) >= 0.0 and float(probe.get("blend", 1.0)) <= 0.5,
		"blend must lie in 0..0.5")

	var map: Dictionary = simulation.get_biome_debug_map()
	var samples := int(WORLD_M / CELL_M) + 1
	_expect(int(map.get("width", 0)) == samples and int(map.get("height", 0)) == samples,
		"the debug map must be one texel per terrain sample, got %s x %s" % [map.get("width"), map.get("height")])
	var data: PackedByteArray = map.get("data", PackedByteArray())
	_expect(data.size() == samples * samples, "the debug map must hold a byte per sample")
	var bounds: Vector4 = map.get("bounds", Vector4.ZERO)
	_expect(bounds.is_equal_approx(Vector4(-WORLD_M * 0.5 - CELL_M * 0.5, -WORLD_M * 0.5 - CELL_M * 0.5,
		samples * CELL_M, samples * CELL_M)), "texel centres must sit on the samples, got %s" % bounds)
	var in_range := true
	for value in data:
		in_range = in_range and value < 14
	_expect(in_range, "every byte must be a class id")
	_expect(int(map.get("revision", -1)) == simulation.get_biome_map_revision(), "the map carries its revision")

	# A patch's biome texture: native samples with a padded border, from the snapshot.
	var patch: Dictionary = simulation.get_biome_patch(Vector2i(0, 0))
	var texels := int(patch.get("width", 0))
	var patch_bytes: PackedByteArray = patch.get("bytes", PackedByteArray())
	var patch_bounds: Vector4 = patch.get("world_bounds", Vector4.ZERO)
	_expect(texels > 2 and int(patch.get("height", 0)) == texels, "a patch texture must be square, got %s" % texels)
	_expect(patch_bytes.size() == texels * texels * 4, "a patch texture must hold four channels")
	_expect(is_equal_approx(patch_bounds.z, texels * 8.0) and is_equal_approx(patch_bounds.x, -WORLD_M * 0.5 - 12.0),
		"patch texels must centre on native samples, got %s" % patch_bounds)
	_expect(int(patch.get("revision", -1)) == simulation.get_biome_map_revision(), "the patch carries the map's revision")
	_expect(simulation.get_biome_patch(Vector2i(-1, 0)).is_empty(), "a patch outside the world has no texture")

	var inside := Rect2(patch_bounds.x + 4.0, patch_bounds.y + 4.0, patch_bounds.z - 8.0, patch_bounds.w - 8.0)
	var floor_grid: Dictionary = simulation.get_floor_blend(inside)
	_expect(floor_grid["bytes"] == patch_bytes, "placement and shader must share the same floor weights")
	var grid: Dictionary = simulation.get_biome_grid(inside)
	var grid_bytes: PackedByteArray = grid.get("bytes", PackedByteArray())
	var grid_width := int(grid.get("width", 0))
	for iz in range(0, int(grid.get("height", 0)), 7):
		for ix in range(0, grid_width, 7):
			var centre: Vector2 = grid["origin"] + (Vector2(ix, iz) + Vector2(0.5, 0.5)) * 8.0
			var primary := int(simulation.get_biome_at(centre.x, centre.y)["primary"])
			_expect(grid_bytes[iz * grid_width + ix] == primary, "grid texel (%d, %d) is the point query's class" % [ix, iz])
	_expect(simulation.get_biome_grid(Rect2(0, 0, 0, 8)).is_empty(), "a rect without area has no grid")

	# The debug view uploads the map while it is on and releases it when it is off.
	var debug := TerrainBiomeDebug.new()
	MetrumDebug.set_visual_mode("terrain_visual", "biome")
	debug.sync(simulation)
	_expect(debug._texture != null, "the biome view must upload the map")
	_expect(debug._texture.get_width() == samples, "the uploaded map must keep its size")
	_check_brush(simulation, debug, samples)
	MetrumDebug.set_visual_mode("terrain_visual", "off")
	debug.sync(simulation)
	_expect(debug._texture == null, "turning the view off must release the map")
	await _check_floor(simulation)

	simulation.queue_free()
	await process_frame
	quit(0 if _failures == 0 else 1)

# A floor without models: a chunk then holds its duff, its cover and the grass's mask.
func _check_floor(simulation: SimulationNode) -> void:
	const MESIC := 0
	simulation.paint_biome(Vector2(-300.0, -300.0), 60.0, MESIC, 3, true)
	simulation.end_biome_stroke()
	var key := Vector2i(-13, -13)
	_expect(simulation.request_floor_layout(key, 0, {}) == 0, "no chunk before the catalogue")
	_expect(not simulation.set_floor_catalogue({"flags": PackedByteArray([0])}), "a part of a catalogue is refused")
	var floor_node := UnderstoryFloor.new()
	_expect(simulation.set_floor_catalogue(floor_node._catalogue()), "the script's catalogue fits")
	var near: Dictionary = await _floor_layout(simulation, simulation.request_floor_layout(key, 0, {}))
	_expect(near.get("wet") == false and near.get("groups") == [] and near.get("solid") == {}, "a dry chunk without plants")
	_expect(near.get("mask", PackedByteArray()).size() == 25 * 25, "the grass's mask, a byte a metre")
	var duff := floor_node._add_duff(near.get("duff", []), floor_node)
	_expect(duff != null, "a forest floor has duff")
	if duff != null:
		var template: Array = UnderstoryFloor.pipeline_prewarm_surfaces()[3]
		_expect(PipelineInventory.surface_key(duff.mesh, 0, duff.material_override)
			== PipelineInventory.surface_key(template[0], 0, template[1]), "the menu compiled the duff's pipeline")
		_expect(duff.material_override.shader == template[1].shader, "and the duff keeps its shader")
	await _check_drape(simulation, key)
	var far: Dictionary = await _floor_layout(simulation, simulation.request_floor_layout(Vector2i(-4, -4), -1, {}))
	var cover: PackedByteArray = far.get("cover", PackedByteArray())
	_expect(cover.size() == 65 * 65 * 2 and cover.count(0) < cover.size() / 2, "the far chunk's cover holds floor")
	_expect(far.get("land") == PackedFloat32Array() and far.get("water") == PackedFloat32Array(), "no patches without a pack")
	_expect(simulation.get_beds_under(Vector2.ZERO, Vector2.UP, Vector2.ONE) == Vector2.ZERO, "no beds on dry land")
	var dropped := simulation.request_floor_layout(key, 0, {})
	simulation.cancel_floor_layout(dropped)
	_expect(simulation.take_floor_layout(dropped).has("gone"), "a cancelled chunk is gone")
	floor_node.free()

# On a hill the chunk stands on the cells the terrain says it draws, whether their graded tiles come in
# the graded renderer's typed array or the script's plain one.
func _check_drape(simulation: SimulationNode, key: Vector2i) -> void:
	simulation.sculpt_terrain(Vector2(-310.0, -296.0), 40.0, 9.0)
	var typed: Array[Vector2i] = []
	var here: Array[Vector2i] = []
	for x in 8:
		for z in 8:
			here.append(Vector2i(x, z))
	var heights := []
	for graded: Variant in [null, [], typed, here]:
		var drawn := {}
		if graded != null:
			drawn = {"patches": {Vector2i.ZERO: {"step": 4, "cells": true, "graded": graded}},
				"half": Vector2.ONE * WORLD_M * 0.5, "span": 512.0}
		var laid: Dictionary = await _floor_layout(simulation, simulation.request_floor_layout(key, 0, drawn))
		var duff: Array = laid.get("duff", [])
		heights.append(duff[Mesh.ARRAY_VERTEX] if not duff.is_empty() else PackedVector3Array())
	_expect(not heights[0].is_empty() and heights[1] != heights[0], "the floor stands on the drawn cells")
	_expect(heights[2] == heights[1], "a typed list of graded tiles is read as a plain one")
	_expect(heights[3] == heights[0], "a graded tile keeps the graded ground")

func _floor_layout(simulation: SimulationNode, serial: int) -> Dictionary:
	_expect(serial > 0, "a chunk asked for has a number")
	for frame in 2000:
		var laid: Dictionary = simulation.take_floor_layout(serial)
		if not laid.is_empty():
			return laid
		await process_frame
	_expect(false, "the chunk came")
	return {}

# One stroke of the brush with the biome view on.
func _check_brush(simulation: SimulationNode, debug: RefCounted, samples: int) -> void:
	const ROCKY := 3
	var centre := Vector2(300.0, 300.0)
	var radius := 40.0
	var rect := Rect2(centre - Vector2(80, 80), Vector2(160, 160))
	var before: Dictionary = simulation.get_biome_grid(rect)
	var revision := simulation.get_biome_map_revision()
	var generation := simulation.get_biome_edit_generation()
	var key := Vector2i(int((centre.x + WORLD_M * 0.5) / 512.0), int((centre.y + WORLD_M * 0.5) / 512.0))
	var patch_generation := simulation.get_biome_patch_generation(key)
	var far_generation := simulation.get_biome_patch_generation(Vector2i(0, 0))
	var stamp: Dictionary = simulation.paint_biome(centre, radius, ROCKY, 1, true)
	_expect(int(stamp.get("refusal", -1)) == 0 and int(stamp.get("changed", 0)) > 0, "a stamp paints: %s" % stamp)
	_expect(simulation.get_biome_map_revision() == revision, "the revision waits for the stroke's end")
	_expect(simulation.get_biome_edit_generation() > generation, "the edit generation moves at once")
	_expect(simulation.get_biome_patch_generation(key) != patch_generation, "the painted patch's generation moves")
	_expect(simulation.get_biome_patch_generation(Vector2i(0, 0)) == far_generation, "a patch away from it keeps its own")
	_expect(int(simulation.get_biome_patch(key).get("generation", -1)) == simulation.get_biome_patch_generation(key),
		"the patch texture carries its generation")
	var after: Dictionary = simulation.get_biome_grid(rect)
	var old_bytes: PackedByteArray = before["bytes"]
	var new_bytes: PackedByteArray = after["bytes"]
	var width := int(after["width"])
	var inside_ok := true
	var outside_ok := true
	for iz in int(after["height"]):
		for ix in width:
			var at: Vector2 = after["origin"] + (Vector2(ix, iz) + Vector2(0.5, 0.5)) * 8.0
			var i := iz * width + ix
			# A texel blends the four samples around its centre: within one sample of the edge
			# either answer is right.
			if at.distance_to(centre) <= radius - CELL_M:
				inside_ok = inside_ok and new_bytes[i] == ROCKY
			elif at.distance_to(centre) >= radius + CELL_M:
				outside_ok = outside_ok and new_bytes[i] == old_bytes[i]
	_expect(inside_ok, "every texel inside the disc is the painted class")
	_expect(outside_ok, "no texel outside the disc changed")
	# The view follows the stamp without waiting for the revision.
	debug._uploaded_ms = -1000000
	debug.follow(simulation)
	_expect(debug._generation == simulation.get_biome_edit_generation() and debug._texture.get_width() == samples,
		"the biome view uploads the painted map")
	_expect(simulation.end_biome_stroke() and simulation.get_biome_map_revision() == revision + 1,
		"the stroke's end moves the revision once")
	_expect(not simulation.end_biome_stroke() and simulation.get_biome_map_revision() == revision + 1,
		"an ended stroke moves nothing")
	_expect(int(simulation.paint_biome(Vector2(5000, 0), 20.0, ROCKY, 2, true).get("refusal", 0)) == 2,
		"a stamp off the map says so")
	_expect(int(simulation.paint_biome(centre, 20.0, 11, 2, true).get("refusal", 0)) == 1,
		"water is not a class to paint")
	var colors: PackedColorArray = simulation.get_biome_debug_colors()
	_expect(colors.size() == 15 and colors[ROCKY].is_equal_approx(Color8(143, 143, 153)),
		"the brush's colours are the biome view's")
