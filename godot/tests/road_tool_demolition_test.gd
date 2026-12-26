# SPDX-License-Identifier: GPL-3.0-or-later

## Roads over zoned land in the road tool (`ZONE-09`, PLAN-RZ test 9), on the parcel town
## (`METRUM_ROAD_DEMOLITION_FIXTURE`, written by the Rust recorder `record_road_demolition_fixture`,
## with its spec beside it in `<fixture>.json`; `PARCEL-10` round R1b, its only save since
## `PARCEL-12` round DF): the painted grid town with houses on built parcels of its house block. A
## stroke through the house block previews valid and outlines the built parcels it takes as Rust
## triangulated them, concave ones included (the scene's triangles read back are Rust's and cover
## the parcels' area), and the outline clears when the stroke moves off to a street that takes
## nothing. The stroke names its demolished buildings in the HUD (the count the recorder measured);
## the click commits and the houses are gone. A stroke over a placed parking lot previews its
## refusal and its click commits nothing.
extends SceneTree

const RoadToolScript := preload("res://scripts/tools/road_tool.gd")
const RoadReasonText := preload("res://scripts/ui/road_reason_text.gd")
const RoadToolHudScript := preload("res://scripts/ui/road_tool_hud.gd")
const TestPacks := preload("res://tests/test_packs.gd")
const PARKING_LOT := "parking:building.parking.small_lot"
const TIMEOUT_MS := 20000

class GradedStub extends RefCounted:
	func show_preview(_frame: Dictionary) -> float:
		return 0.0
	func installed_edit_serial() -> int:
		return 0
	func release_preview(_first_epoch: int, _last_epoch: int) -> void:
		pass

class TerrainStub extends Node3D:
	var graded_tiles := GradedStub.new()

var _failures := 0
var simulation: SimulationNode

func _initialize() -> void:
	call_deferred("_run")

func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures += 1
		push_error(message)

func _run() -> void:
	var fixture := OS.get_environment("METRUM_ROAD_DEMOLITION_FIXTURE")
	_expect(FileAccess.file_exists(fixture), "METRUM_ROAD_DEMOLITION_FIXTURE must name the parcel town's save, got '%s'" % fixture)
	var spec = JSON.parse_string(FileAccess.get_file_as_string(fixture + ".json"))
	_expect(spec is Dictionary and spec.has("parcel_stroke") and spec.has("parking_at"), "the parcel town's spec must load")
	if _failures > 0:
		_finish()
		return
	simulation = SimulationNode.new()
	root.add_child(simulation)
	var warnings := simulation.load_asset_packs(TestPacks.mods_root(), PackedStringArray(["kuopio-test", "parking"]))
	_expect(warnings.is_empty(), "the house and parking packs load: " + warnings)
	_expect(simulation.load_game(fixture), "the parcel town must load")
	simulation.set_simulation_speed(0.0)
	var tool := _road_tool()
	await _test_parcels(tool, spec)
	await _test_house(tool, _points(spec["parcel_stroke"]), int(spec["parcel_count"]))
	await _test_parking_lot(tool, Vector2(spec["parking_at"][0], spec["parking_at"][1]))
	tool.free()
	simulation.free()
	_finish()

func _finish() -> void:
	if _failures == 0:
		print("road_tool_demolition_test: PASS")
	quit(0 if _failures == 0 else 1)

func _points(stroke: Array) -> PackedVector3Array:
	var points := PackedVector3Array()
	for point in stroke:
		points.append(Vector3(point[0], point[1], point[2]))
	return points

func _road_tool() -> Node3D:
	var tool := RoadToolScript.new()
	tool.name = "RoadTool"
	tool.simulation_node = simulation
	tool.terrain_node = TerrainStub.new()
	tool.add_child(tool.terrain_node)
	tool.make_chunks()
	tool.blueprint_mesh = MeshInstance3D.new()
	tool.add_child(tool.blueprint_mesh)
	tool.attach_hud(RoadToolHudScript.new())
	tool.set_lanes(1, 1)
	tool.active = true
	var generation := simulation.get_network_render_generation()
	_expect(tool.chunks.update(generation) == generation, "the resident chunks hydrate before the preview")
	return tool

# Previews `points` until `done` holds for the preview: the road tool's land follows the city
# a simulation frame after a change, so a stroke previewed earlier may not see it yet.
func _preview_until(tool: Node3D, points: PackedVector3Array, done: Callable) -> Dictionary:
	var deadline := Time.get_ticks_msec() + TIMEOUT_MS
	while true:
		tool._begin_stroke(points[0])
		tool.set_scripted_pointer(true, points[-1])
		tool._process(1.0 / 60.0)
		if done.call(tool._preview) or Time.get_ticks_msec() > deadline:
			return tool._preview
		tool.cancel_road()
		await process_frame
	return {}

# Clicks the previewed stroke and waits for Rust's answer and, when it committed, for the render
# generation: the simulation thread answers before the frame that publishes the edit's snapshot, so
# a poll between the two reads the generation from before the road (`ROAD-133`). True when the
# stroke committed and published. The core's own generation says at once whether it committed.
func _click(tool: Node3D, points: PackedVector3Array) -> bool:
	var generation := simulation.get_network_render_generation()
	var core_generation := int(simulation.get_road_benchmark_state()["generation"])
	if not tool._commit_segment(points[-1]):
		return false
	var deadline := Time.get_ticks_msec() + TIMEOUT_MS
	while tool._commit_request_id > 0 and Time.get_ticks_msec() < deadline:
		tool._process(1.0 / 60.0)
		await process_frame
	_expect(tool._commit_request_id == 0, "the commit must answer")
	if int(simulation.get_road_benchmark_state()["generation"]) == core_generation:
		return false
	while simulation.get_network_render_generation() == generation and Time.get_ticks_msec() < deadline:
		await process_frame
	return simulation.get_network_render_generation() > generation

# The stroke through the house block takes the `count` houses on built parcels the recorder's
# hover took; the click takes them.
func _test_house(tool: Node3D, points: PackedVector3Array, count: int) -> void:
	var before: Dictionary = simulation.get_road_benchmark_state()
	var preview := await _preview_until(tool, points, func(p: Dictionary) -> bool: return int(p.get("demolish_count", 0)) > 0)
	_expect(preview.get("is_valid", false), "a stroke over built parcels is valid: %s" % preview.get("invalid_reason", ""))
	_expect(count > 0 and int(preview.get("demolish_count", 0)) == count, "the stroke demolishes the houses: %s of %d" % [preview.get("demolish_count", 0), count])
	var named := "demolishes %d building%s" % [count, "" if count == 1 else "s"]
	_expect(tool.hud.text().contains(named) and (count != 1 or not tool.hud.text().contains("buildings")), "the HUD names the demolition: '%s'" % tool.hud.text())
	_expect(await _click(tool, points), "the stroke over the houses commits")
	var after: Dictionary = simulation.get_road_benchmark_state()
	_expect(int(after["buildings"]) == int(before["buildings"]) - count, "the houses are gone: %d -> %d" % [before["buildings"], after["buildings"]])
	_expect(tool._demolish_mesh == null or not tool._demolish_mesh.visible, "the outline ends with the stroke")
	tool.cancel_road()

# `at`: the point beside a street of the town where the recorder placed the lot and saw a stroke
# onto it refused.
func _test_parking_lot(tool: Node3D, at: Vector2) -> void:
	var placed := simulation.place_service_building(PARKING_LOT, at.x, at.y)
	_expect(placed.is_empty(), "the parking lot places beside the street: " + placed)
	var height := simulation.get_world_surface_height(at)
	var points := PackedVector3Array([Vector3(at.x, height, 80.0), Vector3(at.x, height, 0.0)])
	var before: Dictionary = simulation.get_road_benchmark_state()
	var preview := await _preview_until(tool, points, func(p: Dictionary) -> bool: return not p.get("is_valid", true))
	_expect(not preview.get("is_valid", true) and preview.get("invalid_reason", "") == "plotted_building_overlap", "a placed building's lot refuses the stroke: %s" % preview.get("invalid_reason", ""))
	_expect(tool.hud.text().contains(RoadReasonText.text(preview)), "the HUD words the refusal: '%s'" % tool.hud.text())
	_expect(int(preview.get("demolish_count", -1)) == 0, "a refused stroke takes nothing")
	_expect(tool._demolish_mesh == null or not tool._demolish_mesh.visible, "a refused stroke outlines nothing")
	_expect(not tool._commit_segment(points[-1]), "the click does not queue a refused stroke")
	var after: Dictionary = simulation.get_road_benchmark_state()
	for field in ["generation", "live_edges", "buildings"]:
		_expect(before[field] == after[field], "the refused click changes no %s" % field)
	tool.cancel_road()

# The parcel town: the stroke through the house block outlines the built parcels it takes as
# their polygons, then moved off to the side street it outlines nothing.
func _test_parcels(tool: Node3D, spec: Dictionary) -> void:
	var points := _points(spec["parcel_stroke"])
	var count := int(spec["parcel_count"])
	var preview := await _preview_until(tool, points, func(p: Dictionary) -> bool: return int(p.get("demolish_count", 0)) > 0)
	_expect(preview.get("is_valid", false), "the stroke through the house block is valid: %s" % preview.get("invalid_reason", ""))
	_expect(int(preview.get("demolish_count", 0)) == count, "it takes the houses on parcels: %s of %d" % [preview.get("demolish_count", 0), count])
	var fill: PackedVector3Array = preview.get("demolish_parcels", PackedVector3Array())
	var lines: PackedVector3Array = preview.get("demolish_parcel_lines", PackedVector3Array())
	_expect(fill.size() >= 3 * count and fill.size() % 3 == 0, "a triangle list for the parcels: %d" % fill.size())
	_expect(lines.size() >= 6 * count and lines.size() % 2 == 0, "their outlines as point pairs: %d" % lines.size())
	_expect(int(spec["parcel_concave"]) > 0, "concave parcels among those taken: %s" % spec["parcel_concave"])
	var outline: MeshInstance3D = tool._demolish_mesh
	_expect(outline != null and outline.visible and outline.mesh != null, "the parcels are outlined")
	if outline != null and outline.mesh != null:
		_expect(outline.mesh.get_surface_count() == 2, "the outline is a fill and a line surface")
		# The scene's triangles are Rust's triangulation, not a fan from a first corner: a fan of
		# a concave parcel would reach into its notch and cover more than the parcel.
		var drawn: PackedVector3Array = outline.mesh.surface_get_arrays(0)[Mesh.ARRAY_VERTEX]
		_expect(drawn == fill, "the drawn triangles are the ones Rust gave: %d of %d" % [drawn.size(), fill.size()])
		var area := _triangles_area(drawn)
		var rings := _rings_area(lines)
		_expect(absf(area - rings) <= 0.001 * rings, "the triangles cover the parcels' area: %.3f against %.3f" % [area, rings])
	tool.cancel_road()
	var away := _points(spec["away_stroke"])
	preview = await _preview_until(tool, away, func(p: Dictionary) -> bool: return p.get("is_valid", false))
	_expect(preview.get("is_valid", false) and int(preview.get("demolish_count", -1)) == 0, "the side street takes nothing: %s" % preview.get("demolish_count", -1))
	_expect(tool._demolish_mesh == null or not tool._demolish_mesh.visible, "the outline clears when the stroke moves off")
	tool.cancel_road()

# The area of a triangle list on the ground plane, each triangle's taken whole.
func _triangles_area(points: PackedVector3Array) -> float:
	var area := 0.0
	for i in range(0, points.size() - 2, 3):
		var a := points[i]
		var b := points[i + 1]
		var c := points[i + 2]
		area += absf((b.x - a.x) * (c.z - a.z) - (c.x - a.x) * (b.z - a.z)) / 2.0
	return area

# The area inside closed rings given as their edges' point pairs (all wound one way, as Rust
# winds built parcels), by the shoelace sum over the edges.
func _rings_area(pairs: PackedVector3Array) -> float:
	var twice := 0.0
	for i in range(0, pairs.size() - 1, 2):
		twice += pairs[i].x * pairs[i + 1].z - pairs[i + 1].x * pairs[i].z
	return absf(twice) / 2.0
