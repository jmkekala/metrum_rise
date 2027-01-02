# SPDX-License-Identifier: GPL-3.0-or-later

## The shore's upright plants bend in the wind (VEG-47): the lakeshore's upright forms carry their
## height to the floor material, which bends them; the lilies, stones and mats carry none. And the
## script's own copies of water.gdshader's constants match it. Where the water's plants stand is the
## simulation's (floor_layout/rules/tests.rs). Runs headless; with a vegetation pack it also checks
## the pack's models.
extends SceneTree

const Floor := preload("res://scripts/renderers/understory_floor.gd")
const VegetationPack := preload("res://scripts/renderers/vegetation_pack.gd")

var _failures := 0

func _initialize() -> void:
	_shader_rule()
	_wind()
	if _failures > 0:
		push_error("shore_float_wind_test: %d failures" % _failures)
		quit(1)
		return
	print("shore_float_wind_test: ok")
	quit(0)

# The water's colour takes over where the plants end, on their lattice.
func _shader_rule() -> void:
	var code := FileAccess.get_file_as_string("res://assets/materials/water.gdshader")
	for rule: String in ["const float BED_STEP_M = %s;" % Floor.BED_STEP_M,
			"smoothstep(floor_view_end_m.x, floor_view_end_m.y, view_distance_m)"]:
		_expect(code.contains(rule), "water.gdshader's " + rule)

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

func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures += 1
		push_error(message)
