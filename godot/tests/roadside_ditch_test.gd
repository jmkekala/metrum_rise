# SPDX-License-Identifier: GPL-3.0-or-later

## A crossing's pipe ends share one short-range furniture batch in their chunk.
extends SceneTree

const RoadSigns := preload("res://scripts/renderers/road_signs.gd")

func _initialize() -> void:
	var signs := RoadSigns.new()
	var kind := RoadSigns.MODELS.find(RoadSigns.CULVERT)
	signs.set_chunk(Vector2i.ZERO, Vector3.ZERO, PackedFloat32Array([
		-14.0, -0.5, 7.2, -PI * 0.5, kind, 14.0, -0.5, 7.2, PI * 0.5, kind,
	]))
	var batch := signs.get_node_or_null("RoadSigns_0_0/culvert") as MultiMeshInstance3D
	var valid := batch != null and batch.multimesh.instance_count == 2 \
		and batch.multimesh.mesh.get_surface_count() == 1 \
		and is_equal_approx(batch.multimesh.mesh.get_aabb().size.x, 0.46) \
		and batch.visibility_range_end > 0.0 and batch.visibility_range_end < 130.0
	signs.free()
	if not valid:
		push_error("Expected a single short-range batch of two pipe mouths")
	quit(0 if valid else 1)
