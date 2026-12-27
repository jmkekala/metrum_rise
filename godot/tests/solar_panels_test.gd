# SPDX-License-Identifier: GPL-3.0-or-later

## Solar panels on level 3 houses: which houses have them, how they lie, and that the house's own
## mesh stays as it was.
extends SceneTree

const SolarPanels := preload("res://scripts/renderers/solar_panels.gd")
var _failures := 0

func _initialize() -> void:
	_test_which()
	_test_lying()
	_test_added()
	print("solar_panels_test: ", "OK" if _failures == 0 else "%d FAILED" % _failures)
	quit(mini(_failures, 1))

func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures += 1
		push_error(message)

func _test_which() -> void:
	var path := "/pack/omakotitalo_barn_gable_lod2.glb"
	_expect(SolarPanels.poses("kuopio:building.residential.house_3_left_level_3", path).size() == 1, "a level 3 house has panels")
	_expect(SolarPanels.poses("kuopio:building.residential.house_3_left_level_2", path).is_empty(), "a level 2 house has none")
	_expect(SolarPanels.poses("kuopio:building.residential.apartment_1_level_3", "/pack/other_lod0.glb").is_empty(),
		"a house without a measured roof has none")

func _test_lying() -> void:
	for model: String in SolarPanels.ROOFS:
		var roof: Dictionary = SolarPanels.ROOFS[model]
		for pose in SolarPanels.poses("a_level_3", model + "_lod0.glb"):
			var up := pose.basis.y
			_expect(absf(rad_to_deg(up.angle_to(Vector3.UP)) - roof["pitch"]) < 0.01, model + ": the panels have the roof's pitch")
			_expect(Vector3(up.x, 0.0, up.z).normalized().dot(roof["falls"]) > 0.999, model + ": the panels fall the roof's way")
			_expect(pose.basis.z.y < 0.0, model + ": the low edge is the lower one")

func _test_added() -> void:
	var house := ArrayMesh.new()
	house.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, BoxMesh.new().get_mesh_arrays())
	var places := SolarPanels.poses("a_level_3", "rivitalo_varikas_lauta_lod0.glb")
	var before := 0
	for tier in 4:
		var with := SolarPanels.add_to(house, places, tier)
		_expect(house.get_surface_count() == 1, "the house's own mesh is left alone")
		_expect(with.get_surface_count() == 2, "the panels are one more surface")
		_expect(with.surface_get_material(1) is ShaderMaterial, "the panels draw through the buildings' shader")
		var corners: PackedVector3Array = with.surface_get_arrays(1)[Mesh.ARRAY_VERTEX]
		var bounds := AABB(corners[0], Vector3.ZERO)
		for corner in corners:
			bounds = bounds.expand(corner)
		_expect(bounds.position.y > 6.5 and bounds.end.y < 8.0, "the panels are on the roof")
		_expect(bounds.size.x > 34.0 and bounds.size.x < 36.0, "each home of the row has its panels")
		var count := with.surface_get_array_index_len(1)
		_expect(tier == 0 or count <= before, "a farther tier has no more triangles")
		before = count
