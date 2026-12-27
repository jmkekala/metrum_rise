# SPDX-License-Identifier: GPL-3.0-or-later

## Puts the player and what they ride on the water into the lakes' mirror (docs/vehicles.md "Water scooter").
## The mirror (water_reflection.gd) draws a world of its own, so each mesh is drawn there once more, with the
## same mesh, material and bones. Constant work a frame for a handful of meshes, and nothing is drawn while no
## mirror is. A material here must drop what is under the water by `water_reflection_clipped`.
extends Node

# Bones move a figure out of its mesh's own box.
const MARGIN_M := 1.2

# A mesh and its instance in the mirror's world.
var _seen: Dictionary[MeshInstance3D, RID] = {}
var _scenario := RID()


## Mirrors every mesh under `node` that has not been before.
func add(node: Node) -> void:
	for mesh: MeshInstance3D in node.find_children("*", "MeshInstance3D", true, false):
		if not _seen.has(mesh):
			_seen[mesh] = RID()
			mesh.tree_exiting.connect(_drop.bind(mesh))


func _ready() -> void:
	# After whoever moves them.
	process_priority = 1000


func _exit_tree() -> void:
	for mesh in _seen:
		_free(mesh)


func _process(_delta: float) -> void:
	if not _scenario.is_valid():
		var mirror := get_tree().get_first_node_in_group("water_reflections")
		_scenario = mirror.reflection_scenario() if mirror != null else RID()
		if not _scenario.is_valid():
			return
	for mesh in _seen:
		var drawn := mesh.is_visible_in_tree()
		if not _seen[mesh].is_valid():
			if not drawn:
				continue
			_seen[mesh] = _mirror(mesh)
		RenderingServer.instance_set_visible(_seen[mesh], drawn)
		if drawn:
			RenderingServer.instance_set_transform(_seen[mesh], mesh.global_transform)


func _mirror(mesh: MeshInstance3D) -> RID:
	var made := RenderingServer.instance_create2(mesh.mesh.get_rid(), _scenario)
	RenderingServer.instance_geometry_set_cast_shadows_setting(made, RenderingServer.SHADOW_CASTING_SETTING_OFF)
	RenderingServer.instance_set_extra_visibility_margin(made, MARGIN_M)
	for surface in mesh.mesh.get_surface_count():
		var material := mesh.get_active_material(surface)
		if material != null:
			RenderingServer.instance_set_surface_override_material(made, surface, material.get_rid())
	var skin := mesh.get_skin_reference()
	if skin != null:
		RenderingServer.instance_attach_skeleton(made, skin.get_skeleton())
	return made


func _drop(mesh: MeshInstance3D) -> void:
	_free(mesh)
	_seen.erase(mesh)


func _free(mesh: MeshInstance3D) -> void:
	if _seen[mesh].is_valid():
		RenderingServer.free_rid(_seen[mesh])
	_seen[mesh] = RID()
