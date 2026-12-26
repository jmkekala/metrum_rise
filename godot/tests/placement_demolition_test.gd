# SPDX-License-Identifier: GPL-3.0-or-later

## Plotted placements over zoned land (`ZONE-11`, round RZ11b, PLAN-RZ 11.6 test 6): on a street
## lined with houses on built parcels (`METRUM_PLACEMENT_DEMOLITION_FIXTURE`, written by the Rust
## recorder `record_placement_demolition_fixture`, with the houses' front line and the pointers in
## `<fixture>.json`; on parcels since `PARCEL-12` round DF), the service tool's hover over the
## houses names the buildings in its price label and outlines their parcels as Rust triangulated
## them, and the click demolishes them; with the core held by the simulation thread the hover
## answers at once and the tool keeps its last preview. The field editor's drag over a placed lot
## shows the refusal in its hint; its drag over houses names them, and the release takes them. The
## industry tool's extraction area closed over houses does the same. A placed business (`ECON-66`,
## a pack made here from the frozen food factory) has its tile in the Industry menu, and its click
## leaves the tool ready for the next one with no area to draw; its hover, as a service
## building's, notes under the price what the place lacks. Each part loads the fixture afresh. A top-down orthographic camera is moved so the pointer's ray meets the point a step
## needs, so the tools resolve the pointer as they do in the game.
extends SceneTree

const ServiceTool := preload("res://scripts/tools/service_building_tool.gd")
const IndustryTool := preload("res://scripts/tools/industry_building_tool.gd")
const FieldTool := preload("res://scripts/tools/field_edit_tool.gd")
const TestPacks := preload("res://tests/test_packs.gd")
const BuildingsPage := preload("res://scripts/ui/build_menu/buildings_page.gd")
const UserDataBootstrap := preload("res://scripts/core/user_data_bootstrap.gd")
const TIMEOUT_MS := 20000
const FARM := "kuopio-test:building.agricultural.grain_farm_1"
const MINE := "kuopio-test:building.industrial.coal_mine_1"
const PLANT := "kuopio-test:building.power.power_plant_1"
const FACTORY := "building.industrial.food_processing_factory_1"
const MILL_PACK := "mill-test"

class TerrainStub extends Node3D:
	func update_terrain_visuals() -> void:
		pass
	func mark_field_overlay_dirty() -> void:
		pass
	func mark_coal_pit_overlay_dirty() -> void:
		pass

class BuildingsStub extends Node3D:
	func update_all_buildings() -> void:
		pass

var _failures := 0
var simulation: SimulationNode
var _camera: Camera3D
var _fixture := ""
var _spec: Dictionary = {}

func _initialize() -> void:
	call_deferred("_run")

func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures += 1
		push_error(message)

func _run() -> void:
	_fixture = OS.get_environment("METRUM_PLACEMENT_DEMOLITION_FIXTURE")
	_expect(FileAccess.file_exists(_fixture), "METRUM_PLACEMENT_DEMOLITION_FIXTURE must name the street's save, got '%s'" % _fixture)
	var spec = JSON.parse_string(FileAccess.get_file_as_string(_fixture + ".json"))
	_expect(spec is Dictionary and spec.has("lot_pointer"), "the fixture's spec must load")
	if _failures > 0:
		_finish(null)
		return
	_spec = spec
	var scene := Node3D.new()
	root.add_child(scene)
	await _test_service(scene)
	await _test_field(scene)
	await _test_extraction_area(scene)
	await _test_placed_business(scene)
	_finish(scene)

func _finish(scene: Node) -> void:
	if scene != null:
		scene.free()
	if _failures == 0:
		print("placement_demolition_test: PASS")
	quit(0 if _failures == 0 else 1)

func _point(value: Array) -> Vector2:
	return Vector2(value[0], value[1])

# A fresh simulation on the fixture, under `scene` with the stubs and camera the tools look up.
func _load(scene: Node3D, packs := PackedStringArray(["kuopio-test", "parking"])) -> void:
	for child in scene.get_children():
		child.free()
	simulation = SimulationNode.new()
	simulation.name = "SimulationNode"
	scene.add_child(simulation)
	var warnings := simulation.load_asset_packs(TestPacks.mods_root(), packs)
	_expect(warnings.is_empty(), "the packs load: " + warnings)
	_expect(simulation.load_game(_fixture), "the fixture must load")
	simulation.set_simulation_speed(0.0)
	var terrain := TerrainStub.new()
	terrain.name = "Terrain"
	scene.add_child(terrain)
	var buildings := BuildingsStub.new()
	buildings.name = "Buildings"
	scene.add_child(buildings)
	_camera = Camera3D.new()
	_camera.projection = Camera3D.PROJECTION_ORTHOGONAL
	_camera.size = 200.0
	_camera.position = Vector3(0.0, 300.0, 0.0)
	_camera.rotation_degrees = Vector3(-90.0, 0.0, 0.0)
	scene.add_child(_camera)
	_camera.current = true

# Moves the top-down camera so the pointer's ray meets the ground at `target`: the ray is
# vertical, so the ground point moves with the camera.
func _point_at(target: Vector2) -> void:
	var mouse := root.get_mouse_position()
	var hit = simulation.intersect_world_surface(_camera.project_ray_origin(mouse), _camera.project_ray_normal(mouse), true)
	_expect(hit != null, "the pointer is over the ground")
	if hit == null:
		return
	_camera.position += Vector3(target.x - hit.x, 0.0, target.y - hit.z)

# Asks `ask` again on later frames while it answers pending, as the tools do while the
# simulation thread holds the core; its last answer after TIMEOUT_MS.
func _settled(ask: Callable) -> Dictionary:
	var deadline := Time.get_ticks_msec() + TIMEOUT_MS
	var answer: Dictionary = ask.call()
	while bool(answer.get("pending", false)) and Time.get_ticks_msec() < deadline:
		await process_frame
		answer = ask.call()
	_expect(not bool(answer.get("pending", false)), "the simulation answers within %d ms: %s" % [TIMEOUT_MS, answer])
	return answer

# Drives a tool's frame update (its processing is off) on later frames until `settled` holds, as
# its own frames would while the simulation thread holds the core.
func _drive(update: Callable, settled: Callable, what: String) -> void:
	var deadline := Time.get_ticks_msec() + TIMEOUT_MS
	while not settled.call() and Time.get_ticks_msec() < deadline:
		await process_frame
		update.call()
	_expect(settled.call(), "%s within %d ms" % [what, TIMEOUT_MS])

func _buildings() -> int:
	return int(simulation.get_road_benchmark_state()["buildings"])

func _left_click() -> InputEventMouseButton:
	var click := InputEventMouseButton.new()
	click.button_index = MOUSE_BUTTON_LEFT
	click.pressed = true
	click.position = root.get_mouse_position()
	return click

func _test_service(scene: Node3D) -> void:
	_load(scene)
	var tool: Node3D = ServiceTool.new()
	tool.name = "ServiceTool"
	scene.add_child(tool)
	tool.set_process(false)
	tool.active = true
	var asset := str(_spec["lot_asset"])
	tool.select_asset(asset)
	var pointer := _point(_spec["lot_pointer"])
	_point_at(pointer)
	# A paused frame may hold the core: hover until the hover answers.
	var deadline := Time.get_ticks_msec() + TIMEOUT_MS
	while not tool._preview_cache_valid and Time.get_ticks_msec() < deadline:
		tool._update_preview()
		if not tool._preview_cache_valid:
			await process_frame
	var count: int = tool._preview_cache_demolish_count
	_expect(tool._preview_cache_placeable, "the lot over the houses is valid: '%s'" % tool._preview_cache_error)
	_expect(count > 0 and count == int(_spec["lot_demolishes"]), "the hover names the houses the Rust hover took: %d" % count)
	_expect(tool._price_label.text.contains("demolishes %d building" % count), "the price label names the demolition: '%s'" % tool._price_label.text)
	var payload: Dictionary = await _settled(func() -> Dictionary: return simulation.get_service_building_placement_preview(asset, pointer.x, pointer.y))
	var fill: PackedVector3Array = payload.get("demolish_parcels", PackedVector3Array())
	_expect(fill.size() >= 3 * int(_spec["lot_parcels"]) and fill.size() % 3 == 0, "the parcels as a triangle list: %d" % fill.size())
	var mesh: Mesh = tool._demolish_mesh.mesh
	_expect(tool._demolish_mesh.visible and mesh != null, "the taken parcels are outlined")
	if mesh != null:
		var drawn: PackedVector3Array = mesh.surface_get_arrays(0)[Mesh.ARRAY_VERTEX]
		# The fill surface is Rust's triangles of the parcels, as handed.
		_expect(drawn == fill, "the drawn parcel triangles are Rust's: %d" % drawn.size())

	# The simulation thread holds the core: the hover answers at once and the tool keeps its
	# last preview, the core still held after both.
	var label: String = tool._price_label.text
	# The pointer moves first: placing it waits for the core.
	_point_at(pointer + Vector2(5.0, 0.0))
	_expect(simulation.debug_hold_core(20000), "the simulation thread holds the core")
	var held: Dictionary = simulation.get_service_building_placement_preview(asset, pointer.x + 5.0, pointer.y)
	_expect(bool(held.get("pending", false)), "the hover answers pending while the core is held: %s" % held)
	tool._update_preview()
	_expect(tool._price_label.text == label, "the tool keeps its last preview while the core is held")
	_expect(bool(simulation.get_bulldoze_target_at(pointer.x, pointer.y).get("busy", false)), "the hovers left the core held")
	# A waiting call ends the hold.
	simulation.get_bulldoze_target_at(pointer.x, pointer.y, true)

	_point_at(pointer)
	var before := _buildings()
	tool._unhandled_input(_left_click())
	_expect(_buildings() == before - count + 1, "the click demolishes what the hover showed: %d -> %d" % [before, _buildings()])
	_expect(not tool._demolish_mesh.visible, "the outline goes with the click")
	tool.active = false

# The bounds of a placement result's lot corners: x0, x1, z0 (back), z1 (front).
func _lot_bounds(corners: PackedVector3Array) -> Array[float]:
	var bounds: Array[float] = [INF, -INF, INF, -INF]
	for corner in corners:
		bounds[0] = minf(bounds[0], corner.x)
		bounds[1] = maxf(bounds[1], corner.x)
		bounds[2] = minf(bounds[2], corner.z)
		bounds[3] = maxf(bounds[3], corner.z)
	return bounds

func _test_field(scene: Node3D) -> void:
	_load(scene)
	var front_z := float(_spec["front_z"])
	var farm_pointer := _point(_spec["farm_pointer"])
	var placed: Dictionary = simulation.place_industry_building(FARM, farm_pointer.x, farm_pointer.y)
	_expect(bool(placed.get("ok", false)), "the farm stands west of the houses: %s" % placed.get("error", ""))
	var lot := _lot_bounds(placed.get("plot_corners", PackedVector3Array()))
	# The first field, behind the farm's lot and the houses' lots, taking nothing. 10 m behind
	# the lot, so the drags below, whose edge runs back to the farm's corner, pass behind the
	# farm's own lot and yard (`TOOLS-57` TP2: the frozen farm is a cell wider than Kenney's).
	var back := lot[2] - 10.0
	var field := PackedVector2Array([Vector2(lot[0], back - 500.0), Vector2(99.0, back - 500.0), Vector2(99.0, back), Vector2(lot[0], back)])
	var committed: Dictionary = simulation.commit_field_polygon(int(placed["building_id"]), field)
	_expect(bool(committed.get("ok", false)), "the first field stands behind the houses: %s" % committed.get("error", ""))
	# A parking lot east of the houses, plotted land the field may not cover.
	_expect(simulation.place_service_building(str(_spec["lot_asset"]), 90.0, -30.0).is_empty(), "the parking lot stands east of the houses")
	var info: Dictionary = simulation.get_building_info_at(farm_pointer.x, farm_pointer.y)
	_expect(int(info.get("building_id", -1)) == int(placed["building_id"]), "the farm's info: %s" % info)
	var tool: Node3D = FieldTool.new()
	tool.name = "FieldTool"
	scene.add_child(tool)
	tool.set_process(false)
	tool.begin_edit(info)
	_expect(tool.active and tool._handles.size() == 4, "Edit Field opens the field")
	tool._dragged = 2

	# Over the parking lot: its refusal, no outline. A check the held core left pending is asked
	# again on the tool's next frame.
	var settle := func() -> void: tool._process(0.0)
	var checked := func() -> bool: return not tool._check_pending
	_point_at(Vector2(99.0, front_z - 1.0))
	tool._update_drag(true)
	await _drive(settle, checked, "the field check over the parking lot answers")
	_expect(not tool._valid and tool._hint.text.contains("field overlaps a placed building's lot"), "the hint names the plotted lot: '%s'" % tool._hint.text)
	_expect(not tool._demolish_mesh.visible, "a refused drag outlines nothing")

	# Over the houses: their lots outlined and named.
	_point_at(Vector2(60.0, front_z - 1.0))
	tool._update_drag(true)
	await _drive(settle, checked, "the field check over the houses answers")
	var validation: Dictionary = await _settled(func() -> Dictionary: return simulation.validate_field_polygon(int(placed["building_id"]), tool._preview))
	var count := int(validation.get("demolish_count", 0))
	_expect(tool._valid and count > 0, "the drag over the houses is valid and takes them: %s" % validation)
	_expect(tool._hint.text.contains("demolishes %d building" % count), "the hint names the demolition: '%s'" % tool._hint.text)
	var before := _buildings()
	var release := InputEventMouseButton.new()
	release.button_index = MOUSE_BUTTON_LEFT
	release.pressed = false
	tool._input(release)
	_expect(tool._committed == tool._preview and tool._committed[2].distance_to(Vector2(60.0, front_z - 1.0)) < 0.01, "the release commits the drag: %s" % tool._hint.text)
	_expect(_buildings() == before - count, "the release demolishes what the drag showed: %d -> %d" % [before, _buildings()])
	_expect(not tool._demolish_mesh.visible, "the outline goes with the release")
	tool.cancel_edit()

func _test_extraction_area(scene: Node3D) -> void:
	_load(scene)
	var front_z := float(_spec["front_z"])
	var tool: Node3D = IndustryTool.new()
	tool.name = "IndustryTool"
	scene.add_child(tool)
	tool.active = true
	tool.set_process(false)
	tool.selected_asset_id = MINE
	var mine_pointer := _point(_spec["mine_pointer"])
	var placed: Dictionary = simulation.place_industry_building(MINE, mine_pointer.x, mine_pointer.y)
	_expect(bool(placed.get("ok", false)), "the mine stands east of the houses: %s" % placed.get("error", ""))
	var lot := _lot_bounds(placed.get("plot_corners", PackedVector3Array()))
	# As the tool's click leaves it: drawing the mine's area.
	tool._pending_building_id = int(placed["building_id"])
	tool._pending_area_kind = str(placed.get("area_kind", "extractor"))
	tool._mode = tool.Mode.DRAW_POLYGON
	var area: Array[Vector2] = [Vector2(15.0, front_z - 40.0), Vector2(lot[0] - 1.0, front_z - 40.0), Vector2(lot[0] - 1.0, front_z - 1.0), Vector2(15.0, front_z - 1.0)]
	tool._polygon_points.assign(area)
	# The pointer on the first point: the close click's preview, the polygon as drawn.
	_point_at(area[0])
	# The label shows once a quote answered: a pending one keeps it as it was (hidden), and the
	# tool's next frame asks again.
	tool._update_polygon_mesh()
	await _drive(Callable(tool, "_update_polygon_mesh"), func() -> bool: return tool._price_label.visible, "the area quote answers")
	var quote: Dictionary = await _settled(func() -> Dictionary: return simulation.get_industry_area_quote(int(placed["building_id"]), PackedVector2Array(area)))
	var count := int(quote.get("demolish_count", 0))
	_expect(bool(quote.get("ok", false)) and count > 0, "the area over the houses is valid and takes them: %s" % quote)
	_expect(tool._price_label.visible and tool._price_label.text.contains("demolishes %d building" % count), "the quote label names the demolition: '%s'" % tool._price_label.text)
	var before := _buildings()
	tool._commit_polygon()
	_expect(tool._mode == tool.Mode.PLACE_BUILDING, "the close commits the area")
	_expect(_buildings() == before - count, "the close demolishes what the quote showed: %d -> %d" % [before, _buildings()])
	_expect(not tool._area_demolish_mesh.visible, "the outline goes with the commit")
	tool.active = false

# The frozen food factory as a placed business, in a pack of its own beside the test packs.
func _write_mill_pack() -> void:
	var pack := TestPacks.mods_root().path_join(MILL_PACK)
	var asset := pack.path_join("assets").path_join(FACTORY)
	UserDataBootstrap._copy_dir(TestPacks.FROZEN_PACK.path_join("assets").path_join(FACTORY), asset)
	var manifest := FileAccess.get_file_as_string(asset.path_join("asset.toml"))
	var placed := manifest.replace("placement_mode = \"zoned_private\"\nzone_type = \"industrial\"\ndensity = \"low\"\n",
		"placement_mode = \"explicit\"\nprivate_business = true\n")
	_expect(placed != manifest, "the factory's manifest becomes a placed business's")
	var file := FileAccess.open(asset.path_join("asset.toml"), FileAccess.WRITE)
	file.store_string(placed)
	file.close()
	file = FileAccess.open(pack.path_join("pack.toml"), FileAccess.WRITE)
	file.store_string("pack_id = \"%s\"\nschema_version = 1\ndisplay_name = \"Mill test\"\nversion = \"0.1.0\"\nauthor = \"\"\nlicense = \"\"\ndescription = \"\"\n" % MILL_PACK)
	file.close()

# What the build menu's pages read of the input manager.
class MenuInput extends Node:
	var simulation_node: Node

# The industry assets' ids and area kinds, and the items the Buildings page lists for them: each in
# "All" and in the list of its kind.
func _industry_menu() -> Dictionary:
	var page := BuildingsPage.new()
	page.input_manager = MenuInput.new()
	page.input_manager.simulation_node = simulation
	var kinds := {}
	for asset: Dictionary in simulation.get_industry_building_assets():
		kinds[asset["asset_id"]] = asset["area_kind"]
		_expect(asset.has("resource_id") == (asset["area_kind"] != "none"), "only a drawn area has a resource: %s" % asset)
	var listed := {}
	for list: Dictionary in page.lists():
		for found: Dictionary in BuildingsPage.items_of(list):
			if found["asset"].has("area_kind"):
				listed.get_or_add(found["asset"]["asset_id"], []).append(list["id"])
	_expect(listed.size() == kinds.size(), "a tile an asset: %s, %s" % [listed, kinds])
	for id: String in kinds:
		_expect(listed.get(id, []) == ["all", kinds[id]], "%s is listed once under All and its kind: %s" % [id, listed.get(id)])
	page.input_manager.free()
	page.free()
	return kinds

# Hovers `tool` at `pointer` until the hover answers.
func _hover(tool: Node3D, pointer: Vector2) -> void:
	_point_at(pointer)
	tool._clear_preview_cache()
	await _drive(Callable(tool, "_update_preview"), func() -> bool: return tool._preview_cache_valid, "the hover answers")

func _test_placed_business(scene: Node3D) -> void:
	_load(scene)
	var before_menu := _industry_menu()
	_expect(before_menu.size() >= 2 and not before_menu.values().has("none"), "without a placed business the menu holds areas alone: %s" % before_menu)
	_write_mill_pack()
	_load(scene, PackedStringArray(["kuopio-test", "parking", MILL_PACK]))
	var mill := MILL_PACK + ":" + FACTORY
	var menu := _industry_menu()
	_expect(menu.get(mill, "") == "none", "the mill has its tile: %s" % menu)
	menu.erase(mill)
	_expect(menu == before_menu, "the other tiles are as before: %s" % menu)

	var tool: Node3D = IndustryTool.new()
	tool.name = "IndustryTool"
	scene.add_child(tool)
	tool.set_process(false)
	tool.active = true
	tool.select_asset(mill)
	# The street has no census: nobody is without work, and the factory's profile has 24 jobs.
	for pointer: Vector2 in [_point(_spec["mine_pointer"]), _point(_spec["farm_pointer"])]:
		await _hover(tool, pointer)
		_expect(tool._preview_cache_placeable, "the mill's lot is valid: '%s'" % tool._preview_cache_error)
		var lines: PackedStringArray = tool._price_label.text.split("\n")
		_expect(lines[0].begins_with("price $60.0k"), "24 cells at 2,500: '%s'" % lines[0])
		_expect(lines.has("24 jobs, 0 people without work"), "the note stands under the price: %s" % lines)
		var buildings := _buildings()
		var taken: int = tool._preview_cache_demolish_count
		tool._unhandled_input(_left_click())
		_expect(_buildings() == buildings + 1 - taken, "the click places the mill: %d -> %d" % [buildings, _buildings()])
		_expect(tool._mode == tool.Mode.PLACE_BUILDING and tool._pending_building_id == -1 and tool._polygon_points.is_empty(),
			"the tool is ready again, with no area to draw")
	# The same spot again is refused, in red, with no note.
	await _hover(tool, _point(_spec["farm_pointer"]))
	_expect(not tool._preview_cache_placeable and not tool._price_label.text.contains("\n"), "a refusal stands alone: '%s'" % tool._price_label.text)
	var placed := _buildings()
	tool.active = false
	_expect(_buildings() == placed, "leaving the tool keeps the mills")
	tool.free()

	# The service tool draws the same notes.
	_load(scene)
	var service: Node3D = ServiceTool.new()
	service.name = "ServiceTool"
	scene.add_child(service)
	service.set_process(false)
	service.active = true
	service.select_asset(PLANT)
	await _hover(service, _point(_spec["mine_pointer"]))
	_expect(service._preview_cache_placeable and service._price_label.text.contains(" jobs, 0 people without work"),
		"the plant's hover notes its jobs: '%s' '%s'" % [service._price_label.text, service._preview_cache_error])
	service.active = false
