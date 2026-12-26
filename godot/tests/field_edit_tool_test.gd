# SPDX-License-Identifier: GPL-3.0-or-later

## Exercises vertex picking, release commits, rejection rollback and cancellation through the tool,
## the parcels a drag would take outlined and named in the hint (`ZONE-11`), also when the first
## check finds the core held and the next frame asks again without a motion, and the industry tool's
## close click that the roadbed refuses keeping the polygon for the next click.
## Also checks that the farm inspector keeps resident household details beside its business data,
## and that inspecting another building replaces the open inspector window.
## Simulation responses are controlled here; native field geometry/economy have Rust regressions.
extends SceneTree

const FieldTool = preload("res://scripts/tools/field_edit_tool.gd")
const IndustryTool = preload("res://scripts/tools/industry_building_tool.gd")
const Inspector = preload("res://scripts/ui/building_inspector.gd")

class SimulationStub extends Node3D:
	var hit := Vector3.ZERO
	var reject := false
	var reject_area_quote := false
	# Closes refused as while the roadbed compiles, before the commits go through.
	var updating_roadbed := 0
	# Houses a field check names, each with a 10 m parcel outline.
	var demolish := 0
	# Field checks answered pending, as while the simulation thread holds the core.
	var pending := 0
	var commits := 0
	var cancelled_buildings: Array[int] = []
	var previous := PackedVector2Array()
	var boundaries := {
		"plot_corners": PackedVector3Array([Vector3(-10, 0.25, -20), Vector3(10, 0.25, -20), Vector3(10, 0.25, 0), Vector3(-10, 0.25, 0)]),
		"building_site_corners": PackedVector3Array([Vector3(-5, 0.25, -15), Vector3(5, 0.25, -15), Vector3(5, 0.25, -5), Vector3(-5, 0.25, -5)]),
	}
	func place_industry_building(_asset: String, _x: float, _z: float) -> Dictionary:
		var result := boundaries.duplicate()
		result.merge({"ok": true, "building_id": 7, "area_kind": "field"})
		return result
	func commit_field_polygon(_id: int, _polygon: PackedVector2Array) -> Dictionary:
		if updating_roadbed > 0:
			updating_roadbed -= 1
			return {"ok": false, "error": "road surfaces are updating; try again shortly"}
		return {"ok": true, "area_m2": 40000.0}
	func get_industry_area_quote(_id: int, _polygon: PackedVector2Array) -> Dictionary:
		if reject_area_quote:
			return {"ok": false, "error": "field must cover at least 4.0 ha (40000 m²)"}
		return {"ok": true, "area_hectares": 4.0, "build_cost": 80000.0, "imported_utilities_per_day": 48.125}
	# No roads are offered with a farm's field.
	func request_forest_roads_offer(_id: int, _polygon: PackedVector2Array) -> int:
		return 0
	func cancel_pending_industry_building(id: int) -> bool:
		cancelled_buildings.append(id)
		return true
	func get_world_surface_height(_point: Vector2) -> float:
		return 0.0
	func intersect_world_surface(_origin: Vector3, _direction: Vector3, _wait := false) -> Vector3:
		return hit
	func hover_world_surface(_origin: Vector3, _direction: Vector3) -> Vector3:
		return hit
	func pick_building_at(x: float, _z: float) -> Variant:
		return Vector2(0.0 if x < 50.0 else 100.0, 0.0)
	func get_building_info_at(x: float, _z: float) -> Dictionary:
		# Two houses: one centred at the origin and one 100 m east.
		return {"zone_type": "residential", "center_x": 0.0 if x < 50.0 else 100.0, "center_z": 0.0}
	func get_current_minute_of_day() -> int:
		return 0
	func get_current_day() -> int:
		return 0
	func validate_field_polygon(_id: int, _polygon: PackedVector2Array) -> Dictionary:
		if pending > 0:
			pending -= 1
			return {"ok": false, "pending": true, "error": "Simulation busy; release to validate this move."}
		# Each house a 10 m built parcel, as Rust hands them: two triangles and four outline pairs.
		var parcels := PackedVector3Array()
		var lines := PackedVector3Array()
		for house in demolish:
			var x := 10.0 * house
			var square: Array[Vector3] = []
			for corner in [Vector2(x, 0), Vector2(x + 10, 0), Vector2(x + 10, 10), Vector2(x, 10)]:
				square.append(Vector3(corner.x, 0.1, corner.y))
			parcels.append_array([square[0], square[1], square[2], square[0], square[2], square[3]])
			for i in 4:
				lines.append_array([square[i], square[(i + 1) % 4]])
		return {"ok": not reject, "error": "field overlaps a road", "build_cost": 10000.0, "imported_utilities_per_day": 776.875,
			"demolish_count": demolish, "demolish_parcels": parcels, "demolish_parcel_lines": lines}
	func resize_field_polygon(id: int, center: Vector2, expected: PackedVector2Array, polygon: PackedVector2Array) -> Dictionary:
		commits += 1
		previous = expected.duplicate()
		if reject:
			return {"ok": false, "error": "field overlaps a road"}
		return {"ok": true, "building_id": id, "center_x": center.x, "center_z": center.y, "field_polygon": polygon, "field_area_m2": 12000.0, "worker_capacity": 2}

# Swaps the persistent window layout for a bare window so the test writes no user settings.
class FixtureInspector extends Inspector:
	func _create_window_entry(key: String) -> Dictionary:
		var window := Window.new()
		window.visible = false
		window.close_requested.connect(_close_entry.bind(key))
		add_child(window)
		var title := Label.new()
		window.add_child(title)
		var body := VBoxContainer.new()
		window.add_child(body)
		return {"window": window, "title_label": title, "stats_body": body, "anchor_pos": Vector3.ZERO}

class TerrainStub extends Node3D:
	var refreshes := 0
	func mark_field_overlay_dirty() -> void:
		refreshes += 1
	func update_terrain_visuals() -> void:
		pass

class BuildingsStub extends Node3D:
	func update_all_buildings() -> void:
		pass

var _failures := 0

func _initialize() -> void:
	call_deferred("_run")

func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures += 1
		push_error(message)

func _run() -> void:
	var scene := Node3D.new()
	root.add_child(scene)
	var sim := SimulationStub.new()
	sim.name = "SimulationNode"
	scene.add_child(sim)
	var terrain := TerrainStub.new()
	terrain.name = "Terrain"
	scene.add_child(terrain)
	var buildings := BuildingsStub.new()
	buildings.name = "Buildings"
	scene.add_child(buildings)
	var camera := Camera3D.new()
	scene.add_child(camera)
	camera.position = Vector3(50, 150, 180)
	camera.look_at(Vector3(50, 0, 50))
	camera.current = true
	var tool := FieldTool.new()
	scene.add_child(tool)
	var updates: Array[Dictionary] = []
	tool.field_changed.connect(func(_id: int, details: Dictionary): updates.append(details))
	var polygon := PackedVector2Array([Vector2.ZERO, Vector2(100, 0), Vector2(100, 100), Vector2(0, 100)])
	var details := sim.boundaries.duplicate()
	details.merge({"building_id": 7, "center_x": 0.0, "center_z": -10.0, "field_polygon": polygon})
	tool.begin_edit(details)
	_expect(tool._plot_overlay.visible and tool._plot_overlay.mesh != null, "Resizing displays both farm boundaries")
	var boundary_mesh: Mesh = tool._plot_overlay.mesh
	_expect(tool._handles.size() == 4, "Edit Field exposes exactly the existing vertices")
	var press := InputEventMouseButton.new()
	press.button_index = MOUSE_BUTTON_LEFT
	press.pressed = true
	press.position = camera.unproject_position(tool._handles[2].global_position)
	tool._unhandled_input(press)
	_expect(tool._dragged == 2, "Clicking a handle selects that vertex")
	sim.hit = Vector3(140, 0, 100)
	sim.demolish = 2
	# The motion's check finds the core held; the next frame asks again with the pointer still.
	sim.pending = 1
	tool._input(InputEventMouseMotion.new())
	tool._process(0.016)
	_expect(not tool._hint.text.contains("Expansion") and not tool._demolish_mesh.visible, "A pending check shows no quote yet: '%s'" % tool._hint.text)
	tool._process(0.016)
	_expect(sim.commits == 0 and tool._committed == polygon, "Motion must not mutate the committed field")
	_expect(tool._hint.text.contains("Expansion $10000") and tool._hint.text.contains("utilities $777/day"), "Resize shows the Rust construction and utility quote before release")
	_expect(tool._hint.text.contains("demolishes 2 buildings"), "Resize names the buildings it demolishes: '%s'" % tool._hint.text)
	_expect(tool._demolish_mesh.visible and tool._demolish_mesh.mesh != null, "Resize outlines the parcels it takes")
	sim.demolish = 0
	var release := InputEventMouseButton.new()
	release.button_index = MOUSE_BUTTON_LEFT
	tool._input(release)
	_expect(sim.commits == 1 and sim.previous == polygon, "Release commits once against the original polygon")
	_expect(tool._committed[2] == Vector2(140, 100) and terrain.refreshes == 1, "Accepted release refreshes the field")
	_expect(updates.size() == 1 and updates[0]["worker_capacity"] == 2, "Authoritative recalculation reaches the inspector listener")
	_expect(tool._plot_overlay.mesh == boundary_mesh, "Vertex movement reuses the fixed boundary mesh")
	_expect(not tool._demolish_mesh.visible, "The release clears the outline")
	var accepted := tool._committed.duplicate()
	press.position = camera.unproject_position(tool._handles[2].global_position)
	tool._unhandled_input(press)
	sim.reject = true
	sim.hit = Vector3(160, 0, 100)
	tool._input(release)
	_expect(sim.commits == 2 and sim.previous == accepted, "The second release uses the last accepted field")
	_expect(tool._preview == accepted and tool._committed == accepted, "Invalid release restores the last accepted vertices")
	_expect(terrain.refreshes == 1 and updates.size() == 1, "Rejected moves leave committed overlay and details unchanged")
	_expect(tool._hint.text.contains("overlaps a road"), "A rejected move explains the conflict")
	_expect(tool._hint.text.contains("Yellow:") and tool._hint.text.contains("Red:"), "A rejected move keeps the boundary legend visible")
	tool._unhandled_input(press)
	tool.cancel_edit()
	_expect(not tool.active and tool._dragged == -1 and sim.commits == 2, "Cancellation does not commit or delete a farm")
	_expect(not tool._plot_overlay.visible, "Ending a resize hides its boundary guide")
	var industry := IndustryTool.new()
	scene.add_child(industry)
	industry.active = true
	industry.selected_asset_id = "test:farm"
	industry._commit_building_at_mouse()
	_expect(industry._plot_overlay.visible and industry._field_hint.visible, "Drawing a new field immediately displays plot and forbidden-area guides")
	industry._hide_preview_visuals()
	_expect(industry._plot_overlay.visible, "Switching from the building ghost to polygon drawing retains the guide")
	industry._polygon_points.assign(Array(polygon))
	industry._update_polygon_mesh()
	_expect(industry._price_label.visible and industry._price_label.text.contains("setup $80.0k"), "New fields show their area construction quote before commit")
	_expect(industry._price_label.text.contains("utilities $48/day if imported"), "New fields show the imported utility estimate")
	sim.reject_area_quote = true
	industry._update_polygon_mesh()
	_expect(industry._price_label.visible and industry._price_label.text.contains("at least 4.0 ha"), "Undersized fields show the Rust minimum-area rejection during drawing")
	sim.reject_area_quote = false
	# The close click while the roadbed compiles is refused and keeps the polygon; the next
	# click on the first point commits it.
	sim.updating_roadbed = 1
	sim.hit = Vector3(polygon[0].x, 0, polygon[0].y)
	industry._add_polygon_point_at_mouse()
	_expect(industry._mode == industry.Mode.DRAW_POLYGON and industry._polygon_points.size() == 4, "A refused close keeps the polygon")
	_expect(industry._notification_panel.visible and industry._notification_label.text.contains("road surfaces are updating"), "A refused close says why: '%s'" % industry._notification_label.text)
	industry._add_polygon_point_at_mouse()
	_expect(not industry._plot_overlay.visible and not industry._field_hint.visible, "Finishing the polygon clears the guide")
	_expect(sim.cancelled_buildings.is_empty(), "Finishing a polygon preserves its farm")
	industry._commit_building_at_mouse()
	industry.active = false
	_expect(sim.cancelled_buildings == [7], "Deactivation cancels the pending farm exactly once")
	_expect(not industry._plot_overlay.visible and not industry.is_processing(), "Inactive placement tools clear their guides and stop processing")
	industry._process(0.016)
	industry.active = false
	_expect(sim.cancelled_buildings == [7], "Repeated idle updates do not repeat cancellation")
	_test_farm_inspector(scene)
	_test_one_inspector_at_a_time(scene)
	scene.free()
	if _failures == 0:
		print("field_edit_tool_test: PASS")
	quit(0 if _failures == 0 else 1)

func _test_farm_inspector(scene: Node) -> void:
	var inspector := Inspector.new()
	scene.add_child(inspector)
	# Use a small view fixture without persistent window placement or user-data writes.
	var window := Window.new()
	inspector.add_child(window)
	var title := Label.new()
	window.add_child(title)
	var body := VBoxContainer.new()
	window.add_child(body)
	var entry := {"window": window, "title_label": title, "stats_body": body}
	var info := {"zone_type": "utility", "field_resource": "grain", "occupancy": 1,
		"household_capacity": 1, "household_count": 1, "child_count": 2,
		"adult_count": 2, "elder_count": 1, "worker_count": 7, "worker_capacity": 8,
		"household_budget_total": 125.0, "household_budget_avg": 125.0,
		"household_stock_total": 12.0, "household_replenishment_state": "Stable",
		"inventory": [{"name": "machinery", "unit": "kg", "amount": 0.0, "daily_input_units": 1.0}]}
	inspector._populate(entry, info)
	var rows := {}
	# Labels come in label/value pairs (KPI tiles, then the tabs' grids); the tabs' detail wins.
	var labels := body.find_children("*", "Label", true, false)
	for i in range(labels.size() - 1):
		rows[(labels[i] as Label).text] = (labels[i + 1] as Label).text
	_expect(rows.get("Farm Household") == "1 / 1", "Farm inspector retains household occupancy")
	_expect(rows.get("Children") == "2" and rows.get("Adults") == "2" and rows.get("Elders") == "1", "Farm inspector displays resident age groups independently of workers")
	_expect(rows.get("Workers") == "7 / 8", "Household details preserve farm business staffing")
	_expect(rows.get("Household Money") == "$125, $125 average", "Farm inspector shows household money")
	_expect(rows.get("Stored Supplies") == "12.0 kg" and rows.get("Replenishment") == "Stable", "Farm inspector shows household supplies")

	_expect(rows.get("Machinery") == "0.0 kg · uses 1.0 kg/day", "Farm inspector shows empty Machinery stock and upkeep rate")

func _test_one_inspector_at_a_time(scene: Node) -> void:
	var inspector := FixtureInspector.new()
	scene.add_child(inspector)
	_expect(inspector.try_inspect(Vector3.ZERO, Vector2(10, 10)), "Clicking a house opens its inspector")
	var first: Window = inspector._open_windows.values()[0]["window"]
	_expect(inspector.try_inspect(Vector3(100, 0, 0), Vector2(20, 20)), "Clicking another house is handled")
	_expect(inspector._open_windows.size() == 1, "Inspecting another house replaces the open inspector")
	_expect(first.is_queued_for_deletion(), "The previous inspector window is freed")
	_expect(inspector.try_inspect(Vector3(100, 0, 0), Vector2(20, 20)) and inspector._open_windows.is_empty(), "Clicking the same house again closes its inspector")
	inspector.free()
