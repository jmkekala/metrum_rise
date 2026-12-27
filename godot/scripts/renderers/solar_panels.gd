# SPDX-License-Identifier: GPL-3.0-or-later

## Solar panels on the roofs of level 3 houses. A house's tiers get the panels as one more surface
## when the building meshes are loaded, so the panels share the house's batches, distances, shadow
## and reflection, and the house's own model file stays as it is.
extends RefCounted

const WindowMaterials := preload("res://scripts/renderers/window_materials.gd")
## The array of four by two panels, near to far; farther house tiers keep the last.
const TIERS: Array[PackedScene] = [
	preload("res://assets/models/solar/solar_roof_array_4x2_lod0.glb"),
	preload("res://assets/models/solar/solar_roof_array_4x2_lod1.glb"),
	preload("res://assets/models/solar/solar_roof_array_4x2_lod2.glb"),
]
const LEVEL := "_level_3"
## By house model: where arrays lie, as the middle of each on the roof's surface in the model's own
## frame, and the way the roof falls there with its pitch in degrees.
const ROOFS := {
	"omakotitalo_mono_pitch_box": {"falls": Vector3.FORWARD, "pitch": 9.2,
		"at": [Vector3(0.45, 6.819, -0.912)]},
	"omakotitalo_log_ell": {"falls": Vector3.BACK, "pitch": 18.6,
		"at": [Vector3(0.75, 4.288, 4.072)]},
	"omakotitalo_barn_gable": {"falls": Vector3.BACK, "pitch": 39.7,
		"at": [Vector3(0.0, 6.191, 2.545)]},
	"omakotitalo_render_timber": {"falls": Vector3.RIGHT, "pitch": 21.7,
		"at": [Vector3(2.088, 7.225, 2.05)]},
	# One array to a home: six homes of 6 m and four of 7.5 m.
	"rivitalo_varikas_lauta": {"falls": Vector3.FORWARD, "pitch": 9.2,
		"at": [Vector3(-14.6, 7.33, -1.38), Vector3(-8.6, 7.33, -1.38), Vector3(-2.6, 7.33, -1.38),
			Vector3(3.4, 7.33, -1.38), Vector3(9.4, 7.33, -1.38), Vector3(15.0, 7.33, -1.38)]},
	"rivitalo_pulpetti_rappaus": {"falls": Vector3.BACK, "pitch": 6.9,
		"at": [Vector3(-11.25, 6.564, 2.337), Vector3(-3.75, 6.564, 2.337), Vector3(3.75, 6.564, 2.337),
			Vector3(11.25, 6.564, 2.337)]},
}

static var _material: ShaderMaterial

## The poses of the arrays on the house drawn from `path` for `asset_id`; empty for a house without.
static func poses(asset_id: String, path: String) -> Array[Transform3D]:
	var result: Array[Transform3D] = []
	if not asset_id.ends_with(LEVEL):
		return result
	var roof: Dictionary = ROOFS.get(path.get_file().get_basename().get_slice("_lod", 0), {})
	if roof.is_empty():
		return result
	var falls: Vector3 = roof["falls"]
	# An array's low edge is on its +Z side.
	var lying := Basis(Vector3.UP, atan2(falls.x, falls.z)) * Basis(Vector3.RIGHT, deg_to_rad(roof["pitch"]))
	for at: Vector3 in roof["at"]:
		result.append(Transform3D(lying, at))
	return result

## A copy of the house's `mesh` with arrays at `places`, for the house's tier `tier`.
static func add_to(mesh: Mesh, places: Array[Transform3D], tier: int) -> ArrayMesh:
	var scene := TIERS[mini(tier, TIERS.size() - 1)].instantiate()
	var panels: MeshInstance3D = scene.find_children("*", "MeshInstance3D", true, false)[0]
	if _material == null:
		_material = WindowMaterials.create(panels.get_active_material(0) as BaseMaterial3D)
	var tool := SurfaceTool.new()
	for place in places:
		tool.append_from(panels.mesh, 0, place)
	scene.free()
	var result := mesh.duplicate() as ArrayMesh
	tool.commit(result)
	result.surface_set_material(result.get_surface_count() - 1, _material)
	return result
