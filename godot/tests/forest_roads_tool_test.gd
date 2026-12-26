# SPDX-License-Identifier: GPL-3.0-or-later

## The gravel roads offered with a forest area (`ECON-82` round F5), through the industry tool: on a
## street under forest (`METRUM_FOREST_ROADS_FIXTURE`, written by the Rust recorder
## `record_forest_roads_fixture`) a landing, made here from the frozen farm, gets an area reaching
## too far from the street. The offer comes at the corner set, the label names the roads and their
## price, the click that closes the area builds both, and undo takes the roads back alone. An area in
## reach gets no offer and commits as before; a refused offer builds nothing.
extends SceneTree

const IndustryTool := preload("res://scripts/tools/industry_building_tool.gd")
const TestPacks := preload("res://tests/test_packs.gd")
const UserDataBootstrap := preload("res://scripts/core/user_data_bootstrap.gd")
const TIMEOUT_MS := 30000
const PACK := "landing-test"
const FARM := "building.agricultural.grain_farm_1"
const LANDING := "building.industrial.log_landing_1"
const MODEL := "rintamamiestalo_porch_lod3.glb"

var _failures := 0
var simulation: SimulationNode
var _tool: Node3D

func _initialize() -> void:
	call_deferred("_run")

func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures += 1
		push_error(message)

func _run() -> void:
	var fixture := OS.get_environment("METRUM_FOREST_ROADS_FIXTURE")
	_expect(FileAccess.file_exists(fixture), "METRUM_FOREST_ROADS_FIXTURE must name the street's save, got '%s'" % fixture)
	if _failures > 0:
		quit(1)
		return
	_write_landing_pack()
	var scene := Node3D.new()
	root.add_child(scene)
	simulation = SimulationNode.new()
	simulation.name = "SimulationNode"
	scene.add_child(simulation)
	var warnings := simulation.load_asset_packs(TestPacks.mods_root(), PackedStringArray(["kuopio-test", PACK]))
	_expect(warnings.is_empty(), "the packs load: " + warnings)
	_expect(simulation.load_game(fixture), "the fixture must load")
	simulation.set_simulation_speed(0.0)
	_tool = IndustryTool.new()
	_tool.name = "IndustryTool"
	scene.add_child(_tool)
	_tool.set_process(false)
	_tool.active = true
	await _test_far_area()
	await _test_near_area()
	_tool.active = false
	scene.free()
	if _failures == 0:
		print("forest_roads_tool_test: PASS")
	quit(0 if _failures == 0 else 1)

# The frozen farm as a log landing: the forestry profile and a pile bed, with its two stacks.
func _write_landing_pack() -> void:
	var assets := TestPacks.mods_root().path_join(PACK).path_join("assets")
	var farm := TestPacks.FROZEN_PACK.path_join("assets").path_join(FARM)
	UserDataBootstrap._copy_dir(farm, assets.path_join(LANDING))
	var manifest := FileAccess.get_file_as_string(farm.path_join("asset.toml"))
	var landing := manifest.replace("asset_id = \"%s\"" % FARM, "asset_id = \"%s\"" % LANDING)
	landing = landing.replace("economy_profile = \"grain_farm_basic\"", "economy_profile = \"forestry_basic\"")
	landing = landing.replace("resource = \"grain\"\narea_mode = \"player_polygon\"\n",
		"resource = \"logs\"\narea_mode = \"player_polygon\"\n\n[building.pile_bed]\nmin = [4.0, 8.5]\nmax = [17.0, 14.0]\nstack = \"prop.logs.full\"\nlow = \"prop.logs.low\"\n")
	_expect(landing.contains("forestry_basic") and landing.contains("pile_bed"), "the farm's manifest becomes a landing's")
	_write(assets.path_join(LANDING).path_join("asset.toml"), landing)
	for fill: String in ["full", "low"]:
		var folder := assets.path_join("prop.logs." + fill)
		DirAccess.make_dir_recursive_absolute(folder)
		DirAccess.copy_absolute(farm.path_join(MODEL), folder.path_join("stack_lod0.glb"))
		_write(folder.path_join("asset.toml"), "asset_id = \"prop.logs.%s\"\ndisplay_name = \"Stack\"\n\n[prop]\ncategory = \"forestry\"\nbounding_size_m = [6.3, %s, 5.1]\nsnap_mode = \"free\"\nterrain_behavior = \"conform_to_surface\"\n\n[prop.log_stack]\nfill = \"%s\"\ncell_m = [6.5, 5.5]\nvariants = [\"spruce_pine\"]\n\n[[lods]]\nfile = \"stack_lod0.glb\"\ndistance_min_m = 0\n"
			% [fill, "2.95" if fill == "full" else "1.13", fill])
	_write(TestPacks.mods_root().path_join(PACK).path_join("pack.toml"),
		"pack_id = \"%s\"\nschema_version = 1\ndisplay_name = \"Landing test\"\nversion = \"0.1.0\"\nauthor = \"\"\nlicense = \"\"\ndescription = \"\"\n" % PACK)

func _write(path: String, text: String) -> void:
	var file := FileAccess.open(path, FileAccess.WRITE)
	file.store_string(text)
	file.close()

# Runs the tool's own frames until `settled` holds.
func _drive(settled: Callable, what: String) -> void:
	var deadline := Time.get_ticks_msec() + TIMEOUT_MS
	while not settled.call() and Time.get_ticks_msec() < deadline:
		await process_frame
		_tool._process(0.0)
	_expect(settled.call(), "%s within %d ms" % [what, TIMEOUT_MS])

func _roads() -> int:
	return int(simulation.get_road_benchmark_state()["live_edges"])

# Places a landing on the street's `side` (1: +Z) near `x` and sets the corners of an area `depth`
# metres deep behind it, from `west` to `east`; the pointer then stands on the first corner.
func _draw(x: float, side: float, west: float, east: float, depth: float) -> void:
	var placed: Dictionary = simulation.place_industry_building(PACK + ":" + LANDING, x, 8.0 * side)
	_expect(bool(placed.get("ok", false)), "the landing stands: %s" % placed.get("error", ""))
	var back := -INF
	for corner: Vector3 in placed.get("plot_corners", PackedVector3Array()):
		back = maxf(back, corner.z * side)
	back = (back + 1.0) * side
	var far := back + depth * side
	_tool._pending_building_id = int(placed.get("building_id", -1))
	_tool._pending_area_kind = str(placed.get("area_kind", ""))
	_tool._pending_building_footprint = _tool._footprint_from_result(placed.get("plot_corners", PackedVector3Array()))
	_tool._mode = _tool.Mode.DRAW_POLYGON
	for corner: Vector2 in [Vector2(x, back), Vector2(east, back), Vector2(east, far), Vector2(west, far), Vector2(west, back)]:
		_tool._scripted_pointer = corner
		_tool._add_polygon_point_at_mouse()
	_tool._scripted_pointer = _tool._polygon_points[0]
	_expect(_tool._polygon_points.size() == 5 and _tool._roads_request != 0, "each corner set asks for the roads")
	await _drive(func() -> bool: return _tool._roads_request == 0 and _tool._price_label.visible, "the offer answers")

func _test_far_area() -> void:
	var before := _roads()
	await _draw(-300.0, 1.0, -390.0, 390.0, 900.0)
	var offer: Dictionary = _tool._roads_offer
	_expect(bool(offer.get("can_build", false)) and int(offer.get("road_count", 0)) > 1, "roads are offered: %s" % offer)
	var label: String = _tool._price_label.text
	_expect(label.contains("\nBuilds ") and label.contains(" m of gravel road: $"), "the label names the roads: '%s'" % label)
	_expect(_roads() == before, "nothing is laid without the click")

	# A refused offer: the click says why and builds nothing.
	_tool._roads_offer = offer.merged({"can_build": false, "roads_text": "refused here"}, true)
	_tool._add_polygon_point_at_mouse()
	_expect(_roads() == before and _tool._build_request == 0 and _tool._mode == _tool.Mode.DRAW_POLYGON, "a refused offer builds nothing")
	_tool._roads_offer = offer

	var building: int = _tool._pending_building_id
	_tool._add_polygon_point_at_mouse()
	_expect(_tool._build_request != 0, "the closing click builds the offer")
	await _drive(func() -> bool: return _tool._mode == _tool.Mode.PLACE_BUILDING, "the area commits with its roads")
	_expect(_roads() > before, "the roads stand: %d -> %d" % [before, _roads()])
	var info: Dictionary = simulation.get_building_info_at(-300.0, 8.0)
	_expect(int(info.get("building_id", -1)) == building and float(info.get("field_area_m2", 0.0)) > 600000.0, "the landing has its area: %s" % info)

	simulation.undo_action()
	await _drive(func() -> bool: return _roads() == before, "undo takes the roads back")
	info = simulation.get_building_info_at(-300.0, 8.0)
	_expect(float(info.get("field_area_m2", 0.0)) > 600000.0, "the area stays after the undo")

# An area in reach of the street: no offer, and the commit of before.
func _test_near_area() -> void:
	var before := _roads()
	await _draw(300.0, -1.0, -480.0, 480.0, 300.0)
	_expect(_tool._roads_offer.is_empty() and not _tool._price_label.text.contains("gravel"), "no road is offered: '%s'" % _tool._price_label.text)
	_tool._add_polygon_point_at_mouse()
	_expect(_tool._mode == _tool.Mode.PLACE_BUILDING and _roads() == before, "the area commits at once, without a road")
