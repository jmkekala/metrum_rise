# SPDX-License-Identifier: GPL-3.0-or-later

## Tests native both-side zoning (the road fill, terrain consistency, manual groups) through the
## bridge. Reuses the native road fixture helpers.
extends "res://tests/road_junction_preview_test.gd"

func _run() -> void:
	simulation = SimulationNode.new()
	root.add_child(simulation)
	await _test_native()
	await _test_terrain_consistency()
	await _test_manual_group_fill()
	simulation.free()
	if _failures == 0:
		print("zoning_road_tool_test: PASS")
	quit(0 if _failures == 0 else 1)

func _test_native() -> void:
	_expect(simulation.create_blank_world(512.0, 512.0, 8.0, 0.0), "Zoning fixture must load")
	simulation.set_simulation_speed(0.0)
	if not await _commit(PackedVector3Array([Vector3(-96, 0, 0), Vector3(96, 0, 0)])):
		return
	var edge := simulation.get_zoning_road_at(0.0, 0.0)
	_expect(edge >= 0 and simulation.get_zoning_road_at(0.0, 40.0) == -1, "Native picking distinguishes roads from adjacent land")
	var before := simulation.get_zoning_site_dependencies()
	var rejected := simulation.get_zoning_road_preview_packed(edge, 65535, 2, 3, 5.0)
	_expect(rejected.get("parcel_count", 0) > 0 and rejected.get("valid_count", -1) == 0, "Unknown profiles keep red preview lots on both sides")
	_expect(not simulation.apply_zoning_road_at(0.0, 0.0, 65535, 2, 3, 5.0), "Unknown profile cannot commit")
	_expect(simulation.get_zoning_site_dependencies() == before, "Preview and rejected commit do not change terrain or parcels")
	var preview := simulation.get_zoning_road_preview_packed(edge, 0, 2, 3, 5.0)
	_expect(preview.get("parcel_count", 0) > 0 and preview.get("valid_count", -1) == preview.get("parcel_count", 0), "Free lots remain buildable without assets")
	for profile in simulation.get_zone_profiles():
		var zoned := simulation.get_zoning_road_preview_packed(edge, profile.runtime_id, 2, 3, 5.0)
		_expect(zoned.get("valid_count", -1) == preview.parcel_count, "Every zoning density accepts lots without assets")
		_expect(zoned.get("corners") == preview.corners, "Missing assets do not change the road layout")
	_expect(simulation.get_zoning_site_dependencies() == before, "Previews do not change terrain or parcels")
	_expect(simulation.apply_zoning_road_at(0.0, 0.0, 2, 2, 3, 5.0), "Native click commits medium-density lots without assets")
	var parcels := simulation.get_zoning_parcels_overlay()
	_expect(parcels.size() == preview.get("valid_count", -1), "Commit count matches preview")
	var corners: PackedVector3Array = preview.get("corners", PackedVector3Array())
	for index in range(parcels.size()):
		_expect(parcels[index].corners == corners.slice(index * 4, index * 4 + 4), "Committed geometry matches preview exactly")
		_expect(parcels[index].profile_runtime_id == 2, "Committed lots retain their selected density")
	_expect(not simulation.apply_zoning_road_at(0.0, 0.0, 2, 2, 3, 5.0), "Repeated road clicks do not duplicate parcels")
	_expect(simulation.get_zoning_parcels_overlay().size() == parcels.size(), "Repeated click preserves stored parcels")
	simulation.set_no_building_spawn(edge, true)
	_expect(simulation.get_zoning_road_at(0.0, 0.0) == edge, "No-build roads remain explicit hover targets")
	_expect(simulation.get_zoning_road_preview_packed(edge, 0, 2, 3, 5.0).get("parcel_count", 0) == 0, "No-build roads have no placeable preview")
	_expect(not simulation.apply_zoning_road_at(0.0, 0.0, 0, 2, 3, 5.0), "No-build flag blocks road zoning")

func _test_terrain_consistency() -> void:
	_expect(simulation.create_blank_world(512.0, 512.0, 8.0, 0.0), "Terrain zoning fixture must load")
	simulation.set_simulation_speed(0.0)
	if not await _commit(PackedVector3Array([Vector3(-96, 0, 0), Vector3(96, 0, 0)])):
		return
	_expect(simulation.get_registered_asset_ids().is_empty(), "Terrain zoning fixture has no assets")
	var edge := simulation.get_zoning_road_at(0.0, 0.0)
	var flat := simulation.get_zoning_road_preview_packed(edge, 1, 2, 2, 0.0)
	_expect(flat.get("valid_count", 0) > 0, "Flat ground accepts zoning without assets")
	# A 100 m plateau rising right behind the lots around x = 0 and running past the tie-in reach
	# (the graded terrain's 64 m cap, terrain.md T12 (a)): their support footprints' rear rays meet
	# no ground within the 1:2 slope of the road-level pad, at any ring. One step of strength 25
	# (500 m) reaches the target wherever the brush's falloff exceeds 0.2.
	simulation.level_terrain(Vector2(0, 60), 40.0, 100.0, 500.0)
	var reference := simulation.get_zoning_road_preview_packed(edge, 1, 2, 2, 0.0)
	_expect(reference.valid_count > 0 and reference.valid_count < reference.parcel_count, "Steep ground rejects only the affected lots without assets")
	var colors: PackedColorArray = reference.colors
	for profile in simulation.get_zone_profiles():
		if profile.zone_type != "residential":
			continue
		var preview := simulation.get_zoning_road_preview_packed(edge, profile.runtime_id, 2, 2, 0.0)
		_expect(preview.valid_count == reference.valid_count and preview.corners == reference.corners, "Every density has identical terrain eligibility and geometry")
		for index in range(colors.size()):
			_expect((preview.colors[index].r > preview.colors[index].g) == (colors[index].r > colors[index].g), "Every density marks the same steep lots red")
		_expect(not simulation.get_zoning_parcel_preview(0.0, 16.0, profile.runtime_id, 2, 2).get("valid", true), "Single lots use the same asset-independent terrain check")
	_expect(simulation.apply_zoning_road_at(0.0, 0.0, 2, 2, 2, 0.0), "Medium-density road fill commits the terrain-valid subset")
	_expect(simulation.get_zoning_parcels_overlay().size() == reference.valid_count, "Terrain preview and commit accept the same number of lots")

func _test_manual_group_fill() -> void:
	_expect(simulation.create_blank_world(512.0, 512.0, 8.0, 0.0), "Manual group zoning fixture must load")
	simulation.set_simulation_speed(0.0)
	if not await _commit(PackedVector3Array([Vector3(-96, 0, 0), Vector3(96, 0, 0)])):
		return
	for x in [-17.0, 3.0, 23.0]:
		_expect(simulation.apply_zoning_parcel_at(x, -16.0, 1, 2, 2), "Place manual lot north of the road")
	for x in [-34.0, -14.0, 6.0, 26.0, 46.0]:
		_expect(simulation.apply_zoning_parcel_at(x, 16.0, 1, 2, 2), "Place manual lot south of the road")
	var existing := simulation.get_zoning_parcels_overlay()
	var edge := simulation.get_zoning_road_at(0.0, 0.0)
	var preview := simulation.get_zoning_road_preview_packed(edge, 2, 2, 2, 0.0)
	_expect(preview.get("valid_count", 0) == 10, "Automatic fill packs the remaining ten lots around eight manual lots")
	for north in [true, false]:
		var z := -16.0 if north else 16.0
		var manual := simulation.get_zoning_parcel_drag_preview_packed(-86.0, z, 86.0, z, 2, 2, 2, 0.0)
		var manual_corners: PackedVector3Array = manual.get("corners", PackedVector3Array())
		var automatic_corners: PackedVector3Array = preview.get("corners", PackedVector3Array())
		var row_count := 0
		for index in range(0, automatic_corners.size(), 4):
			if (automatic_corners[index].z < 0.0) != north:
				continue
			row_count += 1
			var matched := false
			for manual_index in range(0, manual_corners.size(), 4):
				if manual_corners.slice(manual_index, manual_index + 4) == automatic_corners.slice(index, index + 4):
					matched = true
			_expect(matched, "Manual drag and automatic fill use identical anchored lots")
		_expect(manual_corners.size() == row_count * 4, "Manual drag contains exactly its automatic road row")
	_expect(simulation.apply_zoning_road_at(0.0, 0.0, 2, 2, 2, 0.0), "Fill around both manual groups")
	var placed := simulation.get_zoning_parcels_overlay()
	_expect(placed.size() == existing.size() + preview.get("valid_count", 0), "Fill commits exactly the previewed additions")
	for index in range(existing.size()):
		_expect(placed[index] == existing[index], "Automatic fill preserves manual parcels and profiles")
	var corners: PackedVector3Array = preview.get("corners", PackedVector3Array())
	for index in range(placed.size() - existing.size()):
		_expect(placed[existing.size() + index].corners == corners.slice(index * 4, index * 4 + 4), "Anchored fill preview and committed geometry match")
	for north in [true, false]:
		var centers: Array[float] = []
		for parcel in placed:
			var center: Vector3 = (parcel.corners[0] + parcel.corners[1]) * 0.5
			if (center.z < 0.0) == north:
				centers.append(center.x)
		centers.sort()
		for index in range(1, centers.size()):
			_expect(absf(centers[index] - centers[index - 1] - 20.0) < 0.002, "Zero gap joins automatic lots to both ends of each manual group")
	_expect(not simulation.apply_zoning_road_at(0.0, 0.0, 2, 2, 2, 0.0), "A second fill adds no overlapping or duplicate lots")
