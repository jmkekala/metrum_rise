# SPDX-License-Identifier: GPL-3.0-or-later

## The parcel system's drawing (`PARCEL-09` part 2, rounds T2 and F3, `docs/parcels.md` 19.15 and
## 20.8): a test town zoned through the book; the zoned-land overlay and the outlines upload the
## chunks that changed and no other, nothing while idle; a road edit through a zoned block uploads
## the zoned land and outlines of its chunk alone; a terrain edit lays again the outlines of the
## chunk it touches alone (round T2b, outlines laid off the core); pixel probes find the tint and an
## outline where the book says, unzoned ground clear, and the zoning drag's stretch drawn along its
## curb in the value's colour and taken back by a cancel. Needs a rendering display (gamescope's
## headless backend).
extends SceneTree

const OverlayScript := preload("res://scripts/renderers/parcel_paint_overlay.gd")
const OutlinesScript := preload("res://scripts/renderers/parcel_outlines.gd")
const PaintToolScript := preload("res://scripts/tools/paint_tool.gd")
# The ground the probes look at: unshaded, black, with the zoning ground include's tint.
const GROUND_SHADER := """
shader_type spatial;
render_mode unshaded, cull_disabled;
#include "res://scripts/shaders/zoning_ground.gdshaderinc"
varying vec3 world_pos;
void vertex() { world_pos = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz; }
void fragment() {
	vec3 albedo = vec3(0.0);
	vec3 emission = vec3(0.0);
	apply_zoning_ground(world_pos, CAMERA_POSITION_WORLD, albedo, emission);
	ALBEDO = albedo;
}
"""
# The town: streets along x at these lines and along z at these, blocks of 100 m. Block A
# (x 350 to 450) lies in render chunk (0, 0), block B (450 to 550) across the line at 512 m,
# block C (550 to 650) in chunk (1, 0).
const XS := [350.0, 450.0, 550.0, 650.0]
const ZS := [100.0, 200.0]
const SIZE := 256

var _failures := 0
var simulation: SimulationNode
var _viewport: SubViewport
var _camera: Camera3D
var _overlay: Node3D
var _outlines: Node3D
var _tool: Node3D

func _initialize() -> void:
	call_deferred("_run")

func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures += 1
		push_error(message)

func _at(x: float, z: float) -> Vector3:
	return Vector3(x, simulation.get_height_at(Vector2(x, z)), z)

func _commit(a: Vector2, b: Vector2) -> bool:
	var generation := simulation.get_network_render_generation()
	simulation.add_road_with_snap(PackedVector3Array([_at(a.x, a.y), _at(b.x, b.y)]), 1, 1, true)
	var deadline := Time.get_ticks_msec() + 20000
	while Time.get_ticks_msec() < deadline:
		if simulation.get_network_render_generation() > generation:
			return true
		await process_frame
	_expect(false, "a street of the test town must commit")
	return false

# Frames until both renderers have nothing left to fetch (at most `limit`), then two more.
func _settle(limit := 240) -> void:
	for frame in range(limit):
		await process_frame
		if _overlay._pending.is_empty() and _outlines._pending.is_empty() and frame > 4:
			break
	await process_frame
	await process_frame

func _capture() -> Image:
	await process_frame
	await RenderingServer.frame_post_draw
	return _viewport.get_texture().get_image()

func _pixel(image: Image, world: Vector3) -> Color:
	var at := Vector2i(_camera.unproject_position(world).round())
	return image.get_pixelv(at.clamp(Vector2i.ZERO, Vector2i(SIZE - 1, SIZE - 1)))

func _dominant(r: float, g: float, b: float) -> int:
	if r >= g and r >= b:
		return 0
	return 1 if g >= b else 2

func _run() -> void:
	if DisplayServer.get_name() == "headless":
		push_error("This regression needs a rendering display (gamescope's headless backend).")
		quit(2)
		return
	simulation = SimulationNode.new()
	root.add_child(simulation)
	for z in ZS:
		for i in range(XS.size() - 1):
			if not await _commit(Vector2(XS[i], z), Vector2(XS[i + 1], z)):
				quit(1)
				return
	for x in XS:
		if not await _commit(Vector2(x, ZS[0]), Vector2(x, ZS[1])):
			quit(1)
			return
	await process_frame
	_expect(simulation.debug_parcel_paint_fill(Vector2(400, 150), 1) > 0, "block A is filled with houses")
	_expect(simulation.debug_parcel_paint_fill(Vector2(600, 150), 7) > 0, "block C is filled with industry")
	_build_scene()
	await _test_uploads()
	await _test_probes()
	_overlay.shown = false
	_outlines.shown = false
	await process_frame
	simulation.queue_free()
	if _failures == 0:
		print("parcel_draw_test: PASS")
	quit(0 if _failures == 0 else 1)

func _build_scene() -> void:
	var stream := StreamNode.new()
	root.add_child(stream)
	_viewport = SubViewport.new()
	_viewport.size = Vector2i(SIZE, SIZE)
	_viewport.own_world_3d = true
	_viewport.render_target_update_mode = SubViewport.UPDATE_ALWAYS
	root.add_child(_viewport)
	var height := simulation.get_height_at(Vector2(450, 150))
	# A perspective camera straight down, 140 m across: the depth-tested line shader pulls its
	# lines towards the eye, which keeps their screen place only in perspective.
	_camera = Camera3D.new()
	_camera.fov = rad_to_deg(2.0 * atan(70.0 / 200.0))
	_viewport.add_child(_camera)
	_camera.position = Vector3(440, height + 200.0, 150)
	_camera.look_at(Vector3(440, height, 150), Vector3(0, 0, -1))
	_camera.current = true
	var ground := MeshInstance3D.new()
	var plane := PlaneMesh.new()
	plane.size = Vector2(400, 400)
	ground.mesh = plane
	var material := ShaderMaterial.new()
	material.shader = Shader.new()
	material.shader.code = GROUND_SHADER
	ground.material_override = material
	_viewport.add_child(ground)
	ground.position = Vector3(440, height, 150)
	_overlay = OverlayScript.new()
	_overlay.simulation_node = simulation
	_overlay.stream_node = stream
	_viewport.add_child(_overlay)
	_tool = PaintToolScript.new()
	_tool.simulation_node = simulation
	_viewport.add_child(_tool)
	_outlines = OutlinesScript.new()
	_outlines.simulation_node = simulation
	_outlines.stream_node = stream
	_outlines.paint_tool = _tool
	_viewport.add_child(_outlines)

# T2-1, Godot side: changed chunks only; idle uploads nothing.
func _test_uploads() -> void:
	_overlay.shown = true
	_outlines.shown = true
	await _settle()
	_expect(_overlay.uploads == 2 and _overlay.fetches == 2, "the paint of chunks (0, 0) and (1, 0) uploads once each: %d uploads, %d fetches" % [_overlay.uploads, _overlay.fetches])
	_expect(_overlay._revisions.keys().size() == 2 and _overlay._revisions.has(Vector2i(0, 0)) and _overlay._revisions.has(Vector2i(1, 0)), "the painted chunks are resident: %s" % [_overlay._revisions.keys()])
	_expect(_outlines.uploads == 2 and _outlines.resident_chunks() == 2, "the parcels of blocks A and C: two chunk meshes, %d" % _outlines.uploads)
	var counts := [_overlay.uploads, _overlay.fetches, _overlay.state_queries, _overlay.table_uploads, _outlines.uploads, _outlines.fetches, _outlines.state_queries]
	for frame in range(30):
		await process_frame
	var idle := [_overlay.uploads, _overlay.fetches, _overlay.state_queries, _overlay.table_uploads, _outlines.uploads, _outlines.fetches, _outlines.state_queries]
	_expect(idle == counts, "idle frames upload, fetch and ask nothing: %s then %s" % [counts, idle])
	print("parcel_draw_test settled: paint uploads %d (%d bytes, %d table), outlines %d; idle %s" % [_overlay.uploads, _overlay.upload_bytes, _overlay.table_uploads, _outlines.uploads, idle])

	# a gesture in one chunk: that chunk uploads, no other
	var revisions: Dictionary = _overlay._revisions.duplicate()
	var outline_revisions: Dictionary = _outlines._revisions.duplicate()
	_expect(simulation.debug_parcel_paint_fill(Vector2(400, 150), 4) > 0, "block A is filled with shops")
	await _settle()
	_expect(_overlay.uploads == counts[0] + 1 and _overlay.fetches == counts[1] + 1, "one gesture in one chunk uploads that chunk alone: %d, %d" % [_overlay.uploads - counts[0], _overlay.fetches - counts[1]])
	_expect(_overlay._revisions[Vector2i(0, 0)] != revisions[Vector2i(0, 0)] and _overlay._revisions[Vector2i(1, 0)] == revisions[Vector2i(1, 0)], "the chunk uploaded is (0, 0)")
	_expect(_outlines.uploads == counts[4] + 1 and _outlines._revisions[Vector2i(1, 0)] == outline_revisions[Vector2i(1, 0)], "its parcels upload in chunk (0, 0) alone: %d" % (_outlines.uploads - counts[4]))

	# a road edit writes no line, but the zoned land follows the parcels it cuts (round F2): the
	# zoned land and the outlines of the chunk whose parcels changed, no other
	var paint_before := [_overlay.uploads, _overlay.fetches]
	revisions = _overlay._revisions.duplicate()
	var outlines_before: int = _outlines.uploads
	outline_revisions = _outlines._revisions.duplicate()
	await _commit(Vector2(600, 100), Vector2(600, 200))
	await _settle()
	_expect(_overlay.uploads == paint_before[0] + 1 and _overlay._revisions[Vector2i(0, 0)] == revisions[Vector2i(0, 0)] and _overlay._revisions[Vector2i(1, 0)] != revisions[Vector2i(1, 0)], "a street through block C uploads the zoned land of chunk (1, 0) alone: %d" % (_overlay.uploads - paint_before[0]))
	_expect(_outlines.uploads == outlines_before + 1 and _outlines._revisions[Vector2i(0, 0)] == outline_revisions[Vector2i(0, 0)] and _outlines._revisions[Vector2i(1, 0)] != outline_revisions[Vector2i(1, 0)], "a street through block C uploads the outlines of chunk (1, 0) alone: %d" % (_outlines.uploads - outlines_before))

	# T2b-3: a terrain edit inside the 512 m region of chunk (1, 0), more than the regions' 96 m
	# margin from its sides, lays that chunk's outlines again and no other; no paint moves
	paint_before = [_overlay.uploads, _overlay.fetches]
	outlines_before = _outlines.uploads
	outline_revisions = _outlines._revisions.duplicate()
	var grounds: Dictionary = _outlines._grounds.duplicate()
	simulation.sculpt_terrain(Vector2(800, 300), 20.0, 2.0)
	await _settle()
	_expect([_overlay.uploads, _overlay.fetches] == paint_before, "a terrain edit uploads no paint")
	_expect(_outlines.uploads == outlines_before + 1 and _outlines._revisions == outline_revisions and _outlines._grounds[Vector2i(0, 0)] == grounds[Vector2i(0, 0)] and _outlines._grounds[Vector2i(1, 0)] != grounds[Vector2i(1, 0)], "a terrain edit in chunk (1, 0) lays its outlines again alone: %d, grounds %s then %s" % [_outlines.uploads - outlines_before, grounds, _outlines._grounds])

# T2-2, the pixel probes: the tint and an outline where the book says, clear ground elsewhere,
# and a preview drawn and taken back.
func _test_probes() -> void:
	var palette: PackedByteArray = simulation.get_parcel_paint_palette()
	# The read answers busy while the simulation thread holds the core: ask again next frame.
	var parcels: Dictionary = simulation.try_get_parcels_in_chunk(0, 0)
	var deadline := Time.get_ticks_msec() + 20000
	while bool(parcels.get("busy", true)) and Time.get_ticks_msec() < deadline:
		await process_frame
		parcels = simulation.try_get_parcels_in_chunk(0, 0)
	_expect(not bool(parcels.get("busy", true)), "the parcels of chunk (0, 0) are read")
	var points: PackedVector2Array = parcels.points
	var starts: PackedInt32Array = parcels.starts
	var uses: PackedByteArray = parcels.land_uses
	# the largest zoned parcel of block A in view: its centroid inside, its longest edge's middle
	# in view on its outline
	var height := simulation.get_height_at(Vector2(400, 150))
	var in_view := func(at: Vector2) -> bool:
		var px := _camera.unproject_position(Vector3(at.x, height, at.y))
		return px.x > 12 and px.y > 12 and px.x < SIZE - 12 and px.y < SIZE - 12
	var best := -1
	var best_area := 0.0
	var centre := Vector2.ZERO
	var edge := Vector2.ZERO
	for p in range(starts.size()):
		var end := points.size() if p + 1 == starts.size() else starts[p + 1]
		var area := 0.0
		var sum := Vector2.ZERO
		var longest := 0.0
		var middle := Vector2.ZERO
		for k in range(starts[p], end):
			var a := points[k]
			var b := points[starts[p] if k + 1 == end else k + 1]
			area += a.x * b.y - b.x * a.y
			sum += a
			if a.distance_to(b) > longest and in_view.call((a + b) * 0.5):
				longest = a.distance_to(b)
				middle = (a + b) * 0.5
		var mean := sum / float(end - starts[p])
		if uses[p] == 4 and area * 0.5 > best_area and longest > 0.0 and in_view.call(mean):
			best_area = area * 0.5
			best = p
			centre = mean
			edge = middle
	_expect(best >= 0, "block A holds a zoned shop parcel in view")
	if best < 0:
		return
	var image := await _capture()
	# A still of the probes' view when asked (the pictures of `docs/parcels.md` 19.15).
	var still := OS.get_environment("PARCEL_DRAW_STILL")
	if not still.is_empty():
		image.save_png(still)
	var vertices: PackedVector3Array = parcels.vertices
	print("parcel_draw_test outlines: %d vertices, first %s, ground %.3f" % [vertices.size(), vertices[0] if not vertices.is_empty() else Vector3.ZERO, height])
	var tint := _pixel(image, Vector3(centre.x, height, centre.y))
	var line := _pixel(image, Vector3(edge.x, height, edge.y))
	var clear := _pixel(image, Vector3(500, height, 150))
	var shops := Color8(palette[16], palette[17], palette[18])
	print("parcel_draw_test probes: tint %s (palette %s), outline %s, unpainted %s" % [tint, shops, line, clear])
	_expect(tint.get_luminance() > 0.01 and _dominant(tint.r, tint.g, tint.b) == _dominant(shops.r, shops.g, shops.b), "the shop tint lies inside the parcel")
	_expect(line.get_luminance() > 0.45 and line.get_luminance() > tint.get_luminance() + 0.3, "an outline lies on the parcel's edge")
	_expect(clear.r < 0.02 and clear.g < 0.02 and clear.b < 0.02, "unpainted block B is clear")

	# The zoning drag's stretch along block B's south curb (z = 105), shops: drawn along the curb in
	# the shops' colour, its parcels previewed in place of the chunks' standing outlines; a cancel
	# takes both back.
	var probe := Vector3(515, height, 105)
	_tool.value = 4
	_tool._publish(simulation.paint_begin(0, 4, Vector2(470, 103)))
	_tool._publish(simulation.paint_move(Vector2(530, 103)))
	_expect(bool(_tool.preview.get("active", false)) and _outlines.curb_mesh() != null, "the drag's stretch has a curb line")
	var deadline_preview := Time.get_ticks_msec() + 20000
	while (_tool.is_processing() or _outlines.preview_chunks().is_empty()) and Time.get_ticks_msec() < deadline_preview:
		await process_frame
	_expect(not _outlines.preview_chunks().is_empty(), "the drag's parcels are previewed: %s" % [_outlines.preview_chunks()])
	image = await _capture()
	var stretch := _pixel(image, probe)
	print("parcel_draw_test stretch: %s (palette %s)" % [stretch, shops])
	_expect(stretch.get_luminance() > 0.01 and _dominant(stretch.r, stretch.g, stretch.b) == _dominant(shops.r, shops.g, shops.b), "the stretch shows along block B's curb in the shops' colour")
	_tool.cancel()
	_expect(_outlines.preview_chunks().is_empty() and _outlines.curb_mesh() == null, "the cancel takes the preview back")
	image = await _capture()
	var cleared := _pixel(image, probe)
	_expect(cleared.r < 0.02 and cleared.g < 0.02 and cleared.b < 0.02, "a cancelled drag leaves block B's curb clear: %s" % cleared)
