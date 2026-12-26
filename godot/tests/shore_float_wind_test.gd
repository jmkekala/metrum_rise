# SPDX-License-Identifier: GPL-3.0-or-later

## The shore's lilies float on the water the game draws, at every level, and its upright plants
## bend in the wind (VEG-47). A lily's instance stands FLOAT_M over the drawn surface (the water
## level plus water.gdshader's lift), or SUNK_M under it for about SUNK_SHARE of the pads; its
## full and reduced models draw at that instance, and its impostor lies in the plane through it.
## The lakeshore's upright forms carry their height to the floor material, which bends them; the
## lilies, stones and mats carry none. Runs headless; with a vegetation pack it also checks the
## pack's models.
extends SceneTree

const Floor := preload("res://scripts/renderers/understory_floor.gd")
const VegetationPack := preload("res://scripts/renderers/vegetation_pack.gd")

var _failures := 0

func _initialize() -> void:
	_drawn_surface()
	_levels()
	_wind()
	if _failures > 0:
		push_error("shore_float_wind_test: %d failures" % _failures)
		quit(1)
		return
	print("shore_float_wind_test: ok")
	quit(0)

# The lift is water.gdshader's own constant, and each pad floats over the drawn surface or lies
# under it, the sunk ones a share near SUNK_SHARE.
func _drawn_surface() -> void:
	var code := FileAccess.get_file_as_string("res://assets/materials/water.gdshader")
	_expect(code.contains("const float WATER_SURFACE_LIFT_M = %s;" % str(Floor.WATER_SURFACE_LIFT_M)),
		"the floor's lift is water.gdshader's")
	var n := 25
	var ground := _water_ground(n, 5.0, 0.5)
	var drawn := 5.0 + Floor.WATER_SURFACE_LIFT_M
	var sunk := 0
	var total := 0
	for j in 40:
		for i in 40:
			var xz := Vector2(i, j) * 0.3 + Vector2(0.37, 0.11)
			var y := Floor._water_height(ground, Vector2.ZERO, 1.0, xz, true)
			total += 1
			if absf(y - (drawn - Floor.SUNK_M)) < 1e-4:
				sunk += 1
			else:
				_near(y, drawn + Floor.FLOAT_M, "a pad floats over the drawn water at %s" % xz)
	var share := float(sunk) / total
	_expect(absf(share - Floor.SUNK_SHARE) < 0.05, "sunk share %f" % share)

# The bed lattice stamped at band 0, where every level is drawn, first over a full lily cover and
# then over a full reed bed: each level draws at the same instance; a lily floats or sinks as
# above, its impostor lies on the water (custom y 2) and keeps still; a reed's stands (custom y 0)
# and bends by its height. The far chunks' row stands the same plants at the same places.
func _levels() -> void:
	var floor_node: Node3D = Floor.new()
	for kind: Array in Floor.BED_MODELS:
		var indices := PackedInt32Array()
		for name: String in kind:
			indices.append(floor_node._model_index(name))
			floor_node._impostor_layers[name] = floor_node._impostor_layers.size()
		floor_node._bed_models.append(indices)
	var drawn := 5.0 + Floor.WATER_SURFACE_LIFT_M
	for reed in [false, true]:
		var build := _full_bed(reed)
		floor_node._stamp_tile(build, Vector2i(0, 0))
		var counts := {}
		var transforms: Dictionary = build["transforms"]
		for group: String in transforms:
			var level := group.get_slice("#", 0)
			for at: Transform3D in transforms[group]:
				var form := level.get_slice("_", 0)
				if form == "lily":
					_expect(absf(at.origin.y - (drawn + Floor.FLOAT_M)) < 1e-3
						or absf(at.origin.y - (drawn - Floor.SUNK_M)) < 1e-3, "a lily floats or sinks: %f" % at.origin.y)
				elif Floor.WATER_FORMS.has(form):
					_near(at.origin.y, 4.5, "%s roots on the bed" % level)
				var full := level.trim_suffix("_lod1")
				var per: Vector2i = counts.get(full, Vector2i.ZERO)
				counts[full] = per + (Vector2i(0, 1) if level != full else Vector2i(1, 0))
		var custom: Array = build[Floor.IMPOSTOR_KEY]
		var total := 0
		for name: String in counts:
			if name == Floor.IMPOSTOR_KEY:
				continue
			var per: Vector2i = counts[name]
			_expect(per.x == per.y, "%s draws at both levels alike: %s" % [name, per])
			total += per.x
		_expect(total > (60 if reed else 5), "the bed holds plants, got %d" % total)
		if not reed:
			_expect(total < 60, "a lily cover keeps open water, got %d of 100 points" % total)
		_expect(custom.size() == total, "an impostor per plant, got %d of %d" % [custom.size(), total])
		for datum: Color in custom:
			var name: String = floor_node._impostor_layers.find_key(int(datum.r))
			if name.begins_with("lily"):
				_expect(datum.g == 2.0 and datum.b == 0.0, "a lily's impostor lies on the water, still: %s" % datum)
			else:
				_expect(datum.g == 0.0, "%s's impostor stands: %s" % [name, datum])
				if VegetationPack.available():
					_expect(datum.b > 1.0, "%s's impostor bends by its height: %s" % [name, datum])
		# The far row at the same ground reads the same plants.
		var far := []
		for row in 10:
			floor_node._far_water_row(build, row)
		for at: Transform3D in build["water_transforms"]:
			if at.origin.x < 11.4:
				far.append(at.origin)
		for at: Transform3D in transforms.get(Floor.IMPOSTOR_KEY, []):
			if at.origin.x < 11.4:
				_expect(far.has(at.origin), "the far level stands the near plant at %s" % at.origin)
	floor_node.free()
	_shader_rule()

# The water's colour past the plants follows the same rule: its constants are the floor's.
func _shader_rule() -> void:
	var code := FileAccess.get_file_as_string("res://assets/materials/water.gdshader")
	for constant: Array in [["float BED_STEP_M", Floor.BED_STEP_M], ["float BED_JITTER", Floor.BED_JITTER],
			["float BED_CONTRAST", Floor.BED_CONTRAST], ["float BED_GRAIN", Floor.BED_GRAIN],
			["float BED_RUSH_M", Floor.BED_RUSH_M], ["float BED_RUSH", Floor.BED_RUSH],
			["float BED_SEDGE", Floor.BED_SEDGE],
			["vec2 BED_NOISE_M", Floor.BED_NOISE_M], ["vec2 BED_NOISE_WEIGHTS", Floor.BED_NOISE_WEIGHTS],
			["vec2 BED_FILL", Floor.BED_FILL], ["vec2 WATER_PLANT_TINT_M", Floor.PATCH_END_M]]:
		var value: String = "vec2" + str(constant[1]) if constant[1] is Vector2 else str(constant[1])
		_expect(code.contains("const %s = %s;" % [constant[0], value]), "water.gdshader's %s is %s" % constant)
	# water_plant_hash, by hand in 32-bit arithmetic.
	_near(Floor._bed_hash(0, 0), 53706.0 / 65535.0, "the lattice hash")
	_expect(Floor._bed_hash(-3, 5) != Floor._bed_hash(3, 5), "the hash tells signs apart")

# A tile of water 0.5 m deep at 5 m under a full reed bed or a full lily cover.
func _full_bed(reed: bool) -> Dictionary:
	var n := 25
	var bytes := PackedByteArray()
	for j in 6:
		for i in 6:
			bytes.append_array(PackedByteArray([0, 0, 255, 7 if i == 0 else 11]))
	var full := PackedByteArray()
	full.resize(36)
	var none := full.duplicate()
	full.fill(255)
	return {"origin": Vector2.ZERO, "n": n, "level": 0, "ground": _water_ground(n, 5.0, 0.5),
		"biome": {"world_bounds": Vector4(-8, -8, 48, 48), "width": 6, "height": 6, "bytes": bytes},
		"transforms": {}, Floor.IMPOSTOR_KEY: [], Floor.WATER_IMPOSTOR_KEY: [],
		"water_transforms": [], "water_layers": [],
		"plants": {"origin": Vector2(-8, -8), "texel_m": 8.0, "width": 6, "height": 6,
			"reed": full if reed else none, "lily": none if reed else full}}

# The opaque floor material bends a plant by floor_sway_height_m, which the lakeshore's upright
# forms set and the rest leave at 0; the impostor bends and floats in its own shader.
func _wind() -> void:
	var windows := FileAccess.get_file_as_string("res://scripts/shaders/building_windows.gdshader")
	_expect(windows.contains("instance uniform float floor_sway_height_m")
		and windows.contains("floor_wind_bend("), "the floor material carries the wind")
	var impostor := FileAccess.get_file_as_string("res://scripts/shaders/floor_impostor.gdshaderinc")
	_expect(impostor.contains("INSTANCE_CUSTOM.y > 1.5") and impostor.contains("floor_wind_bend("),
		"the floor impostor floats pads and bends plants")
	var grass := FileAccess.get_file_as_string("res://scripts/shaders/grass.gdshader")
	_expect(grass.contains("grass_wind_lean("), "the grass bends by the same lean")
	if not VegetationPack.available():
		return
	var floor_node: Node3D = Floor.new()
	for model: String in ["shore_reed_0", "shore_reed_0_lod1", "shore_sedge_0", "shore_meadowsweet_0",
			"shore_gale_0", "shore_willow_0", "shore_loosestrife_0", "reed_0", "clubrush_0", "fensedge_0"]:
		var height: float = floor_node._sway_height(model)
		_expect(height > 0.5, "%s sways by its height, got %f" % [model, height])
		var material := floor_node._mesh(model).surface_get_material(0) as ShaderMaterial
		_expect(material != null and material.shader.code.contains("floor_sway_height_m"),
			"%s draws with the floor's wind material" % model)
	for model: String in ["lily_0", "lily_0_lod1", "heath_stone_0", "heath_heather_0", "lichen_0"]:
		_expect(floor_node._sway_height(model) == 0.0, "%s keeps still" % model)
	floor_node.free()

# A lattice of `n` points a side at 1 m, all water `depth` deep standing at `level`.
static func _water_ground(n: int, level: float, depth: float) -> Dictionary:
	var heights := PackedFloat32Array()
	var depths := PackedFloat32Array()
	var levels := PackedFloat32Array()
	for i in n * n:
		heights.append(level - depth)
		depths.append(depth)
		levels.append(level)
	var open := PackedByteArray()
	open.resize(n * n)
	return {"n": n, "heights": heights, "water_depth": depths, "water_level": levels, "open": open}

func _near(value: float, expected: float, message: String) -> void:
	_expect(absf(value - expected) < 1e-4, "%s: %f, expected %f" % [message, value, expected])

func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures += 1
		push_error(message)
