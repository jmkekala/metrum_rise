# SPDX-License-Identifier: GPL-3.0-or-later

## The forest floor's drape (understory_floor.gd `_drape`): the ground under the floor is the
## terrain's drawn triangles, a PlaneMesh's on its (1, 0)-(0, 1) diagonal and graded cells' on
## (0, 0)-(1, 1), at the patch's step, not the bilinear source the graded query answers.
## And its water forms (VEG-47): a lily floats on the water's surface, a reed roots on the bed,
## both only in shallow water and only by a shore. And the patch level on slopes (VEG-48): a
## cell lays as many patches down the fall line as keep each one's share of the slope covered.
## And past the patch switch a water form keeps its impostor, which no patch replaces, and the dry
## rim of a water texel grows the shore while a tile with no open ground walks no land set (VEG-47).
## And the floor's far colour is one constant: the terrain's mirrors the duff's, and the rock
## heath's is what its patches draw (VEG-46). And the stand ramp's wander is the shader's value
## noise bit for bit (values from understory_share.gdshaderinc's 32-bit hash, worked by hand).
## And the exposed bedrock takes its share of the ground from the floor: none at zero exposure,
## all of it at full (VEG-48).
extends SceneTree

const Floor := preload("res://scripts/renderers/understory_floor.gd")
const VegetationPack := preload("res://scripts/renderers/vegetation_pack.gd")

var _failures := 0

func _initialize() -> void:
	# A 3 x 3 sample grid starting at grid index (2, 2); one twisted cell at its low corner:
	# h00 0, h10 0, h01 0, h11 4, so the twist is 4.
	var base := PackedFloat32Array([0, 0, 0, 0, 4, 0, 0, 0, 0])
	var first := Vector2i(2, 2)
	var size := Vector2i(3, 3)
	var at := func(fx: float, fz: float) -> Vector2: return Vector2(2.0 + fx, 2.0 + fz)
	# Bilinear: fx fz twist.
	_near(Floor._bilinear(base, first, size, at.call(0.5, 0.5), 1), 1.0, "bilinear at the centre")
	# PlaneMesh: the near triangle is flat (h00, h10, h01 all 0), the far one rises to h11.
	_near(Floor._triangle(base, first, size, at.call(0.25, 0.25), 1, false), 0.0, "PlaneMesh near triangle")
	_near(Floor._triangle(base, first, size, at.call(0.75, 0.75), 1, false), 2.0, "PlaneMesh far triangle")
	_near(Floor._triangle(base, first, size, at.call(0.5, 0.5), 1, false), 0.0, "PlaneMesh on its diagonal")
	# Graded cells: along the (0, 0)-(1, 1) diagonal the height climbs to h11 linearly.
	_near(Floor._triangle(base, first, size, at.call(0.5, 0.5), 1, true), 2.0, "cells on their diagonal")
	_near(Floor._triangle(base, first, size, at.call(0.75, 0.25), 1, true), 1.0, "cells, x side")
	_near(Floor._triangle(base, first, size, at.call(0.25, 0.75), 1, true), 1.0, "cells, z side")
	# Every surface passes through the samples.
	for corner: Vector2 in [Vector2(0, 0), Vector2(0.999, 0.999)]:
		var g: Vector2 = at.call(corner.x, corner.y)
		var expected := 0.0 if corner == Vector2.ZERO else 4.0 * 0.999 * 0.999
		_near(Floor._bilinear(base, first, size, g, 1), expected, "bilinear at %s" % corner)
	# A step of 2 spans the grid's whole 2 x 2 cells with corners at indices 2 and 4: all zero.
	_near(Floor._triangle(base, first, size, Vector2(3.0, 3.0), 2, false), 0.0, "step 2 corners")
	# A cell leaving the samples answers NAN, and the drape leaves that point alone.
	_expect(is_nan(Floor._triangle(base, first, size, Vector2(4.5, 2.5), 1, false)), "outside the samples")
	_expect(is_nan(Floor._bilinear(base, first, size, Vector2(1.5, 2.5), 1)), "before the samples")
	_water_forms()
	_steep_patches()
	_water_kept()
	_water_rim()
	_far_colours()
	_wander()
	_rock()
	if _failures > 0:
		push_error("understory_floor_drape_test: %d failures" % _failures)
		quit(1)
		return
	print("understory_floor_drape_test: ok")
	quit(0)

# understory_wander at these points, from the shader's uint arithmetic: a mismatch moves the
# 3D floor's edge off the terrain's and the grass's.
func _wander() -> void:
	for case: Array in [[Vector2(0.0, 0.0), -1.0], [Vector2(2.25, 1.1), -0.329419],
			[Vector2(-1165.3, 3160.7), -0.966238], [Vector2(8123.9, -2040.2), -0.561752]]:
		_near(Floor._wander(case[0]), case[1], "wander at %s" % case[0])

# One texel of a closed stand (G 255, B 0) at exposure A: the floor's share is the soil's
# (1 - E), and E is exact at both ends whatever the wander.
func _rock() -> void:
	for wander: float in [-1.0, 0.0, 1.0]:
		_near(Floor._rock_share(0.0, wander), 0.0, "no rock at no exposure, wander %s" % wander)
		_near(Floor._rock_share(1.0, wander), 1.0, "all rock at full exposure, wander %s" % wander)
	_near(Floor._rock_share(0.5, 1.0), 0.66, "half exposure wanders by its 0.16")
	var xz := Vector2(2.25, 1.1)
	for exposure: int in [0, 128, 255]:
		var build := {"field": {"world_bounds": Vector4(0, 0, 8, 8), "width": 1, "height": 1,
			"bytes": PackedByteArray([0, 255, 0, exposure])}}
		var rock := Floor._rock_share(exposure / 255.0, Floor._wander(xz))
		# Loose stones give way to the slab by its share; the soil in its joints keeps its plants.
		_near(Floor._floor_share(build, xz, true), 1.0 - rock, "stones beside rock at %d" % exposure)
		_near(Floor._floor_share(build, xz), 1.0, "plants beside rock at %d" % exposure)
	var bare := {"field": {"world_bounds": Vector4(0, 0, 8, 8), "width": 1, "height": 1,
		"bytes": PackedByteArray([0, 255, 0, 255])}}
	_near(Floor._floor_share(bare, xz, true), 0.0, "no loose stone on bare rock")

func _water_forms() -> void:
	_expect(Floor._water_kind("lily_white_a") == 2, "a lily floats")
	_expect(Floor._water_kind("reed_common") == 1, "a reed roots")
	_expect(Floor._water_kind("lichen_cup") == 0 and Floor._water_kind("rock_lily") == 0, "land forms")
	# A 3 x 3 lattice at 1 m from (10, 20): land on the first row, 0.5 m of water on the second,
	# 2 m on the third. Ground at 5, the bed 4.5 and 3; the water stands at 5.
	var ground := {"n": 3,
		"heights": PackedFloat32Array([5, 5, 5, 4.5, 4.5, 4.5, 3, 3, 3]),
		"water_depth": PackedFloat32Array([0, 0, 0, 0.5, 0.5, 0.5, 2, 2, 2]),
		"water_level": PackedFloat32Array([0, 0, 0, 5, 5, 5, 5, 5, 5])}
	var origin := Vector2(10, 20)
	# A lily floats over the surface as drawn (shore_float_wind_test), or lies just under it.
	var lily := Floor._water_height(ground, origin, 1.0, Vector2(11.2, 21.1), true)
	var drawn := 5.0 + Floor.WATER_SURFACE_LIFT_M
	_expect(absf(lily - drawn - Floor.FLOAT_M) < 1e-4 or absf(lily - drawn + Floor.SUNK_M) < 1e-4,
		"a lily at the surface: %f" % lily)
	_near(Floor._water_height(ground, origin, 1.0, Vector2(11.2, 21.1), false), 4.5, "a reed on the bed")
	# Over the importer's deep bed a reed roots WATER_ROOT_M under the surface (VEG-47).
	_near(Floor._water_height(ground, origin, 1.0, Vector2(11, 22), false), 5.0 - Floor.WATER_ROOT_M,
		"a reed over deep water")
	_expect(is_nan(Floor._water_height(ground, origin, 1.0, Vector2(11, 20.2), true)), "none on land")
	_expect(is_nan(Floor._water_height({"n": 3}, origin, 1.0, Vector2(11, 21), true)), "none without depths")
	# The field's densities (get_water_plant_grid) read bilinear between texel centres: reeds for
	# a rooted form, lilies for a floating one; nothing without a field.
	var build := {"plants": {"origin": Vector2(0, 0), "texel_m": 8.0, "width": 2, "height": 1,
		"reed": PackedByteArray([0, 255]), "lily": PackedByteArray([255, 0])}}
	_near(Floor._bed_at(build, Vector2(4, 4), 1), 0.0, "no reeds at the first centre")
	_near(Floor._bed_at(build, Vector2(8, 4), 1), 0.5, "half way between the centres")
	_near(Floor._bed_at(build, Vector2(12, 4), 2), 0.0, "no lilies at the second centre")
	_near(Floor._bed_at(build, Vector2(4, 4), 2), 1.0, "lilies at the first")
	_near(Floor._bed_at({}, Vector2(4, 4), 1), 0.0, "no bed without a field")
	_expect(Floor._bed_in(build, Vector2(0, 0), 4.0), "a bed under the square")
	build["plants"]["reed"] = PackedByteArray([0, 0])
	build["plants"]["lily"] = PackedByteArray([0, 0])
	_expect(not Floor._bed_in(build, Vector2(0, 0), 16.0), "no bed in open water")

# Patches over 4 x 4 cells of a plane rising along x at `grade`: one a cell on level ground and
# gentle slopes, two at a grade of 1.5, three at 3, each cell's spread along the fall line.
func _steep_patches() -> void:
	var floor_node: Node3D = Floor.new()
	floor_node._patch_sets = {"dry_heath": [0, 1, 2, 3, 4, 5]}
	for case: Array in [[0.0, 1], [0.7, 1], [1.5, 2], [3.0, 3]]:
		var grade: float = case[0]
		var n := 9
		var heights := PackedFloat32Array()
		for j in n:
			for i in n:
				heights.append(grade * i * Floor.FAR_STEP_M)
		var cover := PackedByteArray()
		cover.resize(n * n)
		cover.fill(255)
		var build := {"origin": Vector2.ZERO, "n": n, "step": Floor.FAR_STEP_M,
			"ground": {"heights": heights}, "cover": cover, "transforms": [], "layers": [],
			"biome": {"world_bounds": Vector4(-100, -100, 200, 200), "width": 2, "height": 2,
				"bytes": PackedByteArray([255,255,0,2, 255,255,0,2, 255,255,0,2, 255,255,0,2])}}
		for cell in [Vector2i(1, 1), Vector2i(2, 1), Vector2i(1, 2), Vector2i(2, 2)]:
			floor_node._place_patch(build, cell)
		var placed: Array = build["transforms"]
		_expect(placed.size() == 4 * int(case[1]), "grade %.1f: %d patches a cell, got %d in 4" % [
			grade, case[1], placed.size()])
		# Within a cell the patches step down the fall line (x) only, sharing a z.
		if case[1] > 1:
			var a: Transform3D = placed[0]
			var b: Transform3D = placed[1]
			_near(b.origin.z - a.origin.z, 0.0, "grade %.1f: along the fall line" % grade)
			_expect((b.origin - a.origin).length() <= Floor.PATCH_SLOPE_SHARE_M + 0.01,
				"grade %.1f: slope between patches within their share" % grade)
	floor_node.free()

# Past the patch switch a land plant gives way to its set's patch, while the water's lilies and
# reeds, which no patch carries, keep their impostor to the ring's end; the tiles' own water
# placements are left to the bed lattice.
func _water_kept() -> void:
	var floor_node: Node3D = Floor.new()
	var tiles: Array = floor_node._pack_tiles({"tiles": [{"placements": [
		{"name": "shore_sedge_0", "x": 0, "y": 0, "yaw": 0, "size": 1},
		{"name": "lily_0", "x": 1, "y": 0, "yaw": 0, "size": 1},
		{"name": "shore_stone_0", "x": 2, "y": 0, "yaw": 0, "size": 1},
		{"name": "reed_0", "x": 3, "y": 0, "yaw": 0, "size": 1},
		{"name": "rock_0", "x": 4, "y": 0, "yaw": 0, "size": 1}]}]})
	_expect(tiles[0]["kept"] == PackedInt32Array([2]), "kept past the patches: the rocks; the bed lattice places the water forms, got %s" % tiles[0]["kept"])
	floor_node._impostor_layers = {"shore_sedge_0": 0, "lily_0": 1, "reed_0": 2}
	floor_node._patch_sets = {"lakeshore": [0]}
	var far := Floor.BANDS_M.size()
	_expect(floor_node._level_keys("shore_sedge_0", far).is_empty(), "a land plant gives way to its patch")
	_expect(floor_node._level_keys("lily_0", far) == [Floor.WATER_IMPOSTOR_KEY], "a lily keeps its impostor")
	_expect(floor_node._level_keys("reed_0", far) == [Floor.WATER_IMPOSTOR_KEY], "a reed keeps its impostor")
	_expect(floor_node._level_keys("lily_0", 1) == ["lily_0_lod1", Floor.WATER_IMPOSTOR_KEY],
		"near, a lily's reduced model and impostor")
	_expect(floor_node._level_end_m(Floor.WATER_IMPOSTOR_KEY) == 0.0, "the water impostor lasts to the ring's end")
	# Without a patch bake every impostor fades at the ring's end already.
	floor_node._patch_sets = {}
	_expect(floor_node._level_keys("lily_0", far) == [Floor.IMPOSTOR_KEY], "no patches, the plain impostor")
	floor_node.free()

# A water texel's dry rim takes the shore set; a tile only grows land plants with open ground.
func _water_rim() -> void:
	var floor_node: Node3D = Floor.new()
	# Two water samples and a mesic sample on each row.
	var row := PackedByteArray([0, 0, 255, 11, 0, 0, 255, 11, 255, 0, 0, 0])
	var build := {"biome": {"world_bounds": Vector4(0, -4, 24, 16), "width": 3, "height": 2,
		"bytes": row + row}}
	_expect(floor_node._set_at(build, Vector2(8.0, 4.0)) == "lakeshore", "the rim grows the shore")
	# A 13 x 13 lattice at 1 m: one open point at (12, 12) is the tile's far corner.
	var open := PackedByteArray()
	open.resize(169)
	build["n"] = 13
	build["origin"] = Vector2.ZERO
	build["ground"] = {"open": open}
	_expect(Floor._tile_ground(build, Vector2.ZERO, 12.0) == 0, "a tile on water has no open ground")
	open[168] = 1
	build["ground"] = {"open": open}
	_expect(Floor._tile_ground(build, Vector2.ZERO, 12.0) == 1, "its far corner counts")
	floor_node.free()

func _far_colours() -> void:
	var code := FileAccess.get_file_as_string("res://scripts/shaders/terrain_surface.gdshaderinc")
	var at := code.find("UNDERSTORY_FAR_COLORS[7] = vec3[7](")
	_expect(at >= 0, "the terrain names its far colours")
	var found := RegEx.create_from_string("vec3\\(([0-9.]+), ([0-9.]+), ([0-9.]+)\\)").search_all(
		code.substr(at, code.find(");", at) - at))
	_expect(found.size() == Floor.SET_NAMES.size(), "one terrain far colour per set")
	for i in mini(found.size(), Floor.SET_NAMES.size()):
		var far: Color = Floor.DUFF[Floor.SET_NAMES[i]][2]
		for c in 3:
			_near(found[i].get_string(c + 1).to_float(), far[c], "%s far colour %d" % [Floor.SET_NAMES[i], c])
	if not VegetationPack.available():
		return
	for set_name: String in ["dry_heath", "rocky"]:
		var lit := _patch_lit_mean(set_name)
		var far: Color = Floor.DUFF[set_name][2]
		for c in 3:
			_expect(absf(far[c] / lit[c] - 1.0) < 0.03,
				"%s far colour %d: %f, the patches draw %f" % [set_name, c, far[c], lit[c]])

# What a set's patches draw past the floor, as the albedo of a level ground under the same noon
# sun: the mean over their covered texels of the baked albedo times the wrapped sun their
# plants' normals take (vegetation_diffuse_light), in the frame a view 30 degrees down toward the
# sun reads, over eight turns of the patch. O(layers * turns * 64 * 64).
static func _patch_lit_mean(set_name: String) -> Vector3:
	var data: Dictionary = VegetationPack.json(Floor.PATCH_FILE)
	var lit := Vector3.ZERO
	var frames := 0
	for layer: String in data["layers"]:
		if not layer.begins_with(set_name + "_"):
			continue
		var images: Array[Image] = []
		for kind in ["albedo", "normal"]:
			var image := VegetationPack.texture("impostors/floor_patch_%s_%s.dds" % [layer, kind]).get_image()
			image.decompress()
			images.append(image)
		for turn in 8:
			var basis := Basis(Vector3.UP, TAU * turn / 8.0)
			var view := basis * Vector3(0.0, 0.5, -sqrt(0.75))
			var sun := basis * Vector3(0.0, sqrt(0.5), sqrt(0.5))
			# hemi_encode (vegetation_impostor.gdshaderinc) to the nearest of the 8 x 8 frames.
			var a := view / (absf(view.x) + absf(view.y) + absf(view.z))
			var frame := ((Vector2(a.x + a.z, a.x - a.z) * 0.5 + Vector2(0.5, 0.5)) * 8.0
				- Vector2(0.5, 0.5)).round().clamp(Vector2.ZERO, Vector2(7.0, 7.0))
			var sum_lit := Vector3.ZERO
			var count := 0
			for y in 64:
				for x in 64:
					var px := Vector2i(int(frame.x) * 64 + x, int(frame.y) * 64 + y)
					var colour := images[0].get_pixelv(px)
					if colour.a < 0.4:
						continue
					colour = colour.srgb_to_linear()
					var packed := images[1].get_pixelv(px)
					var n := Vector3(packed.r, packed.g, packed.b) * 2.0 - Vector3.ONE
					var wrap := clampf(1.0 - minf(n.length(), 1.0), 0.0, 1.0)
					var n_dot_l := maxf(0.0, (n.normalized().dot(sun) + wrap) / ((1.0 + wrap) * (1.0 + wrap)))
					sum_lit += Vector3(colour.r, colour.g, colour.b) * n_dot_l / sqrt(0.5)
					count += 1
			lit += sum_lit / count
			frames += 1
	return lit / frames

func _near(value: float, expected: float, message: String) -> void:
	_expect(absf(value - expected) < 1e-4, "%s: %f, expected %f" % [message, value, expected])

func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures += 1
		push_error(message)
