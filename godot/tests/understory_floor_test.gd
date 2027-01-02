# SPDX-License-Identifier: GPL-3.0-or-later

## What the forest floor's script decides about its models: past the patch switch a water form keeps
## its impostor, which no patch replaces (VEG-47), and the floor's far colour is one constant: the
## terrain's mirrors the duff's. Where the plants stand is the simulation's (floor_layout/rules/tests.rs).
## With `-- --patch-colours` also whether the heaths' far colour is what their patches draw, which it
## is not at present (VEG-46): the gate runs without. And that every world shader fits a Mac, which
## the floor's patches did not (VEG-68).
extends SceneTree

const Floor := preload("res://scripts/renderers/understory_floor.gd")
const VegetationPack := preload("res://scripts/renderers/vegetation_pack.gd")

# Metal's varyings a shader, one fewer than Vulkan's on most cards, and those the engine takes of them.
const METAL_VARYINGS := 31
const ENGINE_VARYINGS := 15

var _failures := 0

func _initialize() -> void:
	_water_kept()
	_patch_switch()
	_far_colours()
	_varyings_fit_metal()
	if _failures > 0:
		push_error("understory_floor_test: %d failures" % _failures)
		quit(1)
		return
	print("understory_floor_test: ok")
	quit(0)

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
	var far := Floor._bands_m().size()
	_expect(floor_node._levels("shore_sedge_0", far) == 0, "a land plant gives way to its patch")
	_expect(floor_node._levels("lily_0", far) == Floor.WATER_CARD, "a lily keeps its impostor")
	_expect(floor_node._levels("reed_0", far) == Floor.WATER_CARD, "a reed keeps its impostor")
	_expect(floor_node._levels("lily_0", 1) == Floor.REDUCED | Floor.WATER_CARD,
		"near, a lily's reduced model and impostor")
	# Without a patch bake every impostor fades at the ring's end already.
	floor_node._patch_sets = {}
	_expect(floor_node._levels("lily_0", far) == Floor.CARD, "no patches, the plain impostor")
	_expect(Floor._water_kind("lily_white_a") == 2, "a lily floats")
	_expect(Floor._water_kind("reed_common") == 1, "a reed roots")
	_expect(Floor._water_kind("lichen_cup") == 0 and Floor._water_kind("rock_lily") == 0, "land forms")
	floor_node.free()

# At every graphics level the patches take over past the models' switches, inside the ring of single
# plants and before the patches themselves thin out.
func _patch_switch() -> void:
	var levels := Floor.GraphicsLevels
	for level in levels.NAMES.size():
		var plants_m: float = levels.FLOOR_PLANTS_M[level]
		_expect(plants_m > Floor.MODEL_BANDS_M.max() and plants_m <= Floor.FLOOR_FADE_M.y
			and plants_m <= levels.FLOOR_END_M[level].x, "%s's single plants reach %s m" % [levels.NAMES[level], plants_m])
	# The plants end where the patches begin, and both take the sun's shadows as far.
	var floor_node: Node3D = Floor.new()
	floor_node._patch_material = ShaderMaterial.new()
	floor_node._impostor_material = ShaderMaterial.new()
	floor_node._far_water_material = ShaderMaterial.new()
	floor_node._impostor_layers = {"bilberry_0": 0, "fern_0": 1}
	floor_node._impostor_data = Image.create(67, 2, false, Image.FORMAT_RGBAF)
	floor_node.apply_graphics_settings()
	# The plants that cover the floor stay models until the patches come in; the picture of each begins
	# where its model ends.
	var fade_in: Vector2 = floor_node._patch_material.get_shader_parameter("floor_fade_in_m")
	for name: String in floor_node._impostor_layers:
		var told: Color = floor_node._impostor_data.get_pixel(66, floor_node._impostor_layers[name])
		_near(told.g, Floor._impostor_switch_m(name), "%s's picture takes over where its model ends" % name)
	_near(Floor._impostor_switch_m("bilberry_0"), maxf(fade_in.x, Floor.IMPOSTOR_SWITCH_M), "bilberry's model reaches the patches")
	_near(Floor._impostor_switch_m("fern_0"), Floor.IMPOSTOR_SWITCH_M, "a fern's does not")
	# The models say the same, in whatever order they are made: moss shares no material with lichen.
	if VegetationPack.available():
		floor_node._impostor_layers = {"moss_0": 0, "bilberry_0": 1, "lichen_0": 2}
		floor_node._impostor_data = Image.create(67, 3, false, Image.FORMAT_RGBAF)
		for made in 2:
			for name: String in floor_node._impostor_layers:
				floor_node._mesh(name + "_lod1")
			for name: String in floor_node._impostor_layers:
				var material: ShaderMaterial = floor_node._mesh(name + "_lod1").surface_get_material(0)
				_near(material.get_shader_parameter("floor_fade_m").y, Floor._impostor_switch_m(name), "%s's model ends at its switch" % name)
			floor_node._hand_over()
	var band: Variant = floor_node._patch_material.get_shader_parameter("floor_fade_in_m")
	_expect(band is Vector2 and band.y == levels.floor_plants_m(), "the patches fade in to the plants' end, got %s" % band)
	_expect(floor_node._impostor_material.get_shader_parameter("floor_fade_m") == band, "the plants fade out over the same band")
	for name in ["tree_receive_begin_m", "tree_receive_end_m"]:
		var range_m: Variant = floor_node._patch_material.get_shader_parameter(name)
		_expect(range_m != null and floor_node._impostor_material.get_shader_parameter(name) == range_m, "one %s for plants and patches" % name)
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
	if "--patch-colours" not in OS.get_cmdline_user_args() or not VegetationPack.available():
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

# A shader over Metal's limit does not compile on a Mac, and what it draws is missing there, while
# the gate's Vulkan takes it.
func _varyings_fit_metal() -> void:
	for folder: String in ["res://scripts/shaders", "res://assets/materials"]:
		for file in DirAccess.get_files_at(folder):
			if file.get_extension() != "gdshader":
				continue
			var path := folder.path_join(file)
			if not FileAccess.get_file_as_string(path).contains("shader_type spatial"):
				continue
			var used := ENGINE_VARYINGS + _varying_slots(path, {})
			_expect(used <= METAL_VARYINGS, "%s uses %d varyings, a Mac takes %d" % [file, used, METAL_VARYINGS])
	_expect(_varying_slots("res://scripts/shaders/floor_patch_impostor.gdshader", {}) >= 10, "the count follows the includes")

# The varyings a shader file declares with its includes under `defines` (added to), a matrix one a
# column. An `#if` counts unless it asks for the compatibility renderer, which the game does not use.
static func _varying_slots(path: String, defines: Dictionary) -> int:
	var slots := 0
	var open: Array[bool] = [true]
	for line in FileAccess.get_file_as_string(path).split("\n"):
		var words := line.strip_edges().split(" ", false)
		if words.is_empty():
			continue
		match words[0]:
			"#ifdef":
				open.append(open.back() and defines.has(words[1]))
			"#ifndef":
				open.append(open.back() and not defines.has(words[1]))
			"#if":
				open.append(open.back() and not words.has("=="))
			"#else":
				var was: bool = open.pop_back()
				open.append(open.back() and not was)
			"#endif":
				open.pop_back()
			"#define" when open.back():
				defines[words[1]] = true
			"#include" when open.back():
				slots += _varying_slots(line.get_slice("\"", 1), defines)
			"varying" when open.back():
				var type := words[2] if words[1] in ["flat", "smooth"] else words[1]
				slots += int(type.right(1)) if type.begins_with("mat") else 1
	return slots

func _near(value: float, expected: float, message: String) -> void:
	_expect(absf(value - expected) < 1e-4, "%s: %f, expected %f" % [message, value, expected])

func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures += 1
		push_error(message)
