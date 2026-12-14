# SPDX-License-Identifier: GPL-3.0-or-later

## Native road reference layouts through the production chunk renderer and terrain mesh (the
## cells' lattice checks went with the cells, `PARCEL-12`).
## Set METRUM_ZONE_REFERENCE_DIR for PNGs and a manifest; use a real rendering device.
extends "res://tests/road_junction_preview_test.gd"

var _records: Array[Dictionary] = []
var _output := ""

func _run() -> void:
	_output = OS.get_environment("METRUM_ZONE_REFERENCE_DIR")
	if not _output.is_empty():
		_expect(DisplayServer.get_name() != "headless", "Reference PNGs require a real renderer")
		_expect(DirAccess.make_dir_recursive_absolute(_output) == OK, "Capture directory must exist")
		if _failures != 0:
			quit(1)
			return
	simulation = SimulationNode.new()
	simulation.name = "SimulationNode"
	root.add_child(simulation)
	for fixture in _fixtures():
		await _reference(fixture)
	if not _output.is_empty():
		var manifest := {"engine": Engine.get_version_info(), "adapter": RenderingServer.get_video_adapter_name(), "vendor": RenderingServer.get_video_adapter_vendor(), "fixtures": _records, "failures": _failures}
		var file := FileAccess.open(_output.path_join("manifest.json"), FileAccess.WRITE)
		_expect(file != null, "Reference manifest must open")
		if file != null:
			file.store_string(JSON.stringify(manifest, "\t"))
	simulation.free()
	if _failures == 0:
		print("zoning_reference_test: PASS (%d layouts)" % _records.size())
	quit(0 if _failures == 0 else 1)

func _path(points: Array, angle: float = 0.0) -> PackedVector3Array:
	var result := PackedVector3Array()
	for point: Vector2 in points:
		point = point.rotated(angle)
		result.append(Vector3(point.x, 0.0, point.y))
	return result

func _commit(points: PackedVector3Array, forward: int = 1, backward: int = 1) -> bool:
	# The synchronous preview the production tool submits with the click (`ROAD-68-E`).
	var preview: Dictionary = simulation.preview_road(points, forward, backward, true)
	_expect(preview.get("is_valid", false), "Reference road preview %s: %s" % [points, preview.get("invalid_reason", "missing")])
	if not preview.get("is_valid", false):
		return false
	var request := simulation.add_road_with_snap(points, forward, backward, true)
	var deadline := Time.get_ticks_msec() + 20000
	while Time.get_ticks_msec() < deadline:
		var result: Variant = simulation.get_road_commit_result(request)
		if result is Dictionary:
			_expect(result.get("committed", false), "Reference road %s: %s" % [points, result])
			return bool(result.get("committed", false))
		await process_frame
	_expect(false, "Reference road commit did not settle: %s" % points)
	return false

func _fixtures() -> Array[Dictionary]:
	var block := [[Vector2(-100, -200), Vector2(-100, 200)], [Vector2(-100, -150), Vector2(200, -150)], [Vector2(30, -150), Vector2(30, 150)], [Vector2(-100, 150), Vector2(30, 150)]]
	var curve: Array = []
	for i in range(33):
		var x := -320.0 + i * 20.0
		curve.append(Vector2(x, sin(x / 110.0) * 105.0))
	return [
		{"name": "01_curved_groups", "size": 400.0, "height": 620, "roads": [curve]},
		{"name": "02_straight_six_rows", "size": 450.0, "roads": [[Vector2(0, -180), Vector2(0, 180)]]},
		{"name": "03_orthogonal_t", "size": 480.0, "roads": [[Vector2(-120, -190), Vector2(-120, 190)], [Vector2(-120, 0), Vector2(220, 0)]]},
		{"name": "04_orthogonal_block", "size": 460.0, "roads": block},
		{"name": "05_angled_junctions", "size": 610.0, "roads": [[Vector2(-250, 180), Vector2(260, -120)], [Vector2(-70, -180), Vector2(-70, 200)], [Vector2(-10, -240), Vector2(90, -20)]]},
		{"name": "06_competing_roads", "size": 550.0, "roads": [[Vector2(-130, -210), Vector2(-55, 210)], [Vector2(65, -210), Vector2(65, 210)]]},
		{"name": "07_mixed_paint", "size": 220.0, "height": 480, "roads": [[Vector2(-280, 0), Vector2(280, 0)]]},
		{"name": "08_rotated_block", "size": 590.0, "roads": block, "rotation": 0.35},
	]

func _reference(fixture: Dictionary) -> void:
	var failures_before := _failures
	_expect(simulation.create_blank_world(2048.0, 2048.0, 8.0, 0.0), "Reference world must load")
	simulation.set_simulation_speed(0.0)
	for points: Array in fixture.roads:
		if not await _commit(_path(points, fixture.get("rotation", 0.0))):
			return
	var viewport := SubViewport.new()
	viewport.size = Vector2i(1440, fixture.get("height", 960))
	viewport.own_world_3d = true
	viewport.render_target_update_mode = SubViewport.UPDATE_ALWAYS
	root.add_child(viewport)
	var scene := Node3D.new()
	viewport.add_child(scene)
	simulation.reparent(scene)
	var camera := Camera3D.new()
	scene.add_child(camera)
	camera.position = Vector3(0, 750, 170)
	camera.projection = Camera3D.PROJECTION_ORTHOGONAL
	camera.size = fixture.size
	camera.far = 2500.0
	camera.look_at(Vector3.ZERO)
	camera.current = true
	var environment := WorldEnvironment.new()
	environment.environment = Environment.new()
	environment.environment.background_mode = Environment.BG_COLOR
	environment.environment.background_color = Color(0.15, 0.19, 0.14)
	environment.environment.ambient_light_source = Environment.AMBIENT_SOURCE_COLOR
	environment.environment.ambient_light_color = Color.WHITE
	environment.environment.ambient_light_energy = 0.7
	scene.add_child(environment)
	var light := DirectionalLight3D.new()
	light.rotation_degrees = Vector3(-60, -25, 0)
	scene.add_child(light)
	var road := RoadToolScript.new()
	road.name = "RoadTool"
	road.simulation_node = simulation
	road.make_chunks()
	var generation := simulation.get_network_render_generation()
	# `_commit` returns at the commit's first published generation, and the commit's deferred
	# work can advance it once more (seen under load: the update then refuses the older one for
	# good). Ask each frame for the generation current then.
	var chunks_deadline := Time.get_ticks_msec() + 20000
	var updated: int = road.chunks.update(generation)
	while updated != generation and Time.get_ticks_msec() < chunks_deadline:
		await process_frame
		generation = simulation.get_network_render_generation()
		updated = road.chunks.update(generation)
	_expect(updated == generation, "Reference uses the committed road chunks")
	road.chunks.remove_child(road.chunks.chunk_root)
	scene.add_child(road.chunks.chunk_root)
	var road_chunks: int = road.chunks.chunks.size()
	var water := Node3D.new()
	water.name = "Water"
	scene.add_child(water)
	# The streaming core decides the patches' residency (`RENDER-32-M`).
	var stream := StreamNode.new()
	stream.name = "StreamNode"
	scene.add_child(stream)
	var terrain := TerrainScript.new()
	terrain.name = "Terrain"
	scene.add_child(terrain)
	# The ack is the renderer's, which only tries the core (`CODE-25`): on a loaded machine the
	# simulation thread can hold it (the commit's lot plan), and an unacknowledged network keeps
	# the terrain renderer from taking its dirty patches. No renderer retries it here, so retry.
	var acked := simulation.acknowledge_network_render(generation)
	var ack_deadline := Time.get_ticks_msec() + 20000
	while not acked and Time.get_ticks_msec() < ack_deadline:
		await process_frame
		# the generation can still advance (see the chunks' update above): take its chunks first
		var current := simulation.get_network_render_generation()
		if current != generation and road.chunks.update(current) == current:
			generation = current
		acked = simulation.acknowledge_network_render(generation)
	_expect(acked, "%s: the committed road chunks are acknowledged" % fixture.name)
	var terrain_deadline := Time.get_ticks_msec() + 20000
	while simulation.is_terrain_dirty() and Time.get_ticks_msec() < terrain_deadline:
		await process_frame
	_expect(not simulation.is_terrain_dirty(), "Production terrain must settle")
	for frame in range(5):
		await process_frame
	var png := ""
	if not _output.is_empty():
		await RenderingServer.frame_post_draw
		png = str(fixture.name) + ".png"
		_expect(viewport.get_texture().get_image().save_png(_output.path_join(png)) == OK, "Reference image must save")
	_records.append({"name": fixture.name, "image": png, "road_chunks": road_chunks, "camera_size_m": fixture.size, "passed": _failures == failures_before})
	print("zone_reference %s road_chunks=%d" % [fixture.name, road_chunks])
	simulation.reparent(root)
	road.free()
	viewport.free()
	await process_frame
