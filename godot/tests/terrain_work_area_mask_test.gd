# SPDX-License-Identifier: GPL-3.0-or-later

## The terrain's work area masks (`ECON-51` round PT-4b): one upload a site change, none while
## nothing changes or no site ever was, the texels and bounds as Rust gave them.
extends SceneTree

const WorkAreaMask := preload("res://scripts/renderers/terrain_work_area_mask.gd")

class Sites extends RefCounted:
	var size := Vector2(2, 2)
	var bounds := Vector4.ZERO
	var data := PackedByteArray()

	func get_peat_field_overlay_size() -> Vector2:
		return size

	func get_peat_field_overlay_world_bounds() -> Vector4:
		return bounds

	func get_peat_field_overlay_data() -> PackedByteArray:
		return data

var _failures := 0

func _initialize() -> void:
	var sites := Sites.new()
	var mask := WorkAreaMask.new(&"get_peat_field_overlay", Image.FORMAT_RG8, &"peat_field_texture",
		&"peat_field_world_bounds")
	_expect(mask.refresh(sites, 3) and mask.uploads == 1, "the first refresh gives a texture")
	_expect(not mask.refresh(sites, 4) and mask.uploads == 1,
		"a site of another kind uploads nothing while there is no field")

	sites.size = Vector2(4, 3)
	sites.bounds = Vector4(-10, 20, 8, 6)
	sites.data.resize(24)
	sites.data.fill(7)
	_expect(not mask.refresh(sites, 4), "nothing is asked for before the revision moves")
	_expect(mask.refresh(sites, 5) and mask.uploads == 2, "a new field is one upload")
	for frame in 100:
		_expect(not mask.refresh(sites, 5), "a resting field asks for nothing")
	_expect(mask.uploads == 2, "a resting field uploads nothing")
	_expect(mask.texture.get_size() == Vector2(4, 3), "the texture has the mask's size")

	var held := mask.texture
	sites.data.fill(9)
	_expect(mask.refresh(sites, 6) and mask.uploads == 3 and mask.texture == held,
		"a change of the same size is one upload into the held texture")
	sites.data.resize(5)
	_expect(not mask.refresh(sites, 7) and mask.uploads == 3, "a payload that does not fit is refused")
	sites.data.resize(24)
	_expect(mask.refresh(sites, 7) and mask.uploads == 4, "and asked for again")
	mask.dirty = true
	_expect(mask.refresh(sites, 7) and mask.uploads == 5, "a dirty mask is taken again")

	var material := ShaderMaterial.new()
	material.shader = load("res://assets/materials/terrain.gdshader")
	mask.bind(material)
	_expect(material.get_shader_parameter("peat_field_texture") == mask.texture
		and material.get_shader_parameter("peat_field_world_bounds") == sites.bounds, "both are bound")

	sites.size = Vector2(2, 2)
	sites.bounds = Vector4.ZERO
	sites.data.clear()
	_expect(mask.refresh(sites, 8) and mask.world_bounds == Vector4.ZERO, "the last field removed clears it")
	if _failures == 0:
		print("PASS terrain_work_area_mask_test")
	quit(_failures)

func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures += 1
		push_error(message)
