# SPDX-License-Identifier: GPL-3.0-or-later

## Rendered regression for the lots' generated kerbs (`RENDER-83`): a square paving island
## kerbed on all four sides by Rust's own planner and rows (the asset editor's lot check), drawn
## with the game's piece mesh and `lot_edge.gdshader`, seen four times with the camera and the
## sun turned together a quarter at a time. The island is square, so every view shows the same
## kerbs in the same light: each screen region's kerb brightness must match across the turns. A
## mirrored instance row draws its lit faces as back faces with inward normals (dark), which only
## some of the four sides would have.
extends SceneTree

const Materials := preload("res://scripts/renderers/world_materials.gd")
# The background, kept out of the kerb pixels.
const BACKGROUND := Color(1.0, 0.0, 1.0)
# Largest allowed spread of one region's mean kerb luminance over the four turns.
const TOLERANCE := 0.03
var failures := 0

func _initialize() -> void:
	call_deferred("run")

func expect(condition: bool, message: String) -> void:
	if not condition:
		failures += 1
		push_error(message)

func settle(frames: int = 8) -> void:
	for frame in frames:
		await process_frame
		await RenderingServer.frame_post_draw

# The island's rows: a 6 m square of asphalt (a raised kerb) in the middle of a 20 m lot whose
# street lies far beyond, so no side is cut and all four corners mitre.
func island_rows() -> PackedFloat32Array:
	var lot := {"anchors": [], "mesh_parts": [], "frontage_forward": [0.0, 0.0, 1.0],
		"lot_half_extents": [20.0, 20.0],
		"site_surfaces": [{"material": "asphalt", "vertices": [[-3.0, -3.0], [3.0, -3.0], [3.0, 3.0], [-3.0, 3.0]]}]}
	var payload: Dictionary = JSON.parse_string(AssetAuthoringPolicy.new().parking_diagnostics_json(
		JSON.stringify(lot), PackedFloat32Array()))
	return PackedFloat32Array(payload.get("edge_rows", []))

# Mean kerb luminance in the four screen triangles between the diagonals: near (bottom), far
# (top), left and right; -1 for a region without kerb pixels.
func region_means(image: Image) -> Array[float]:
	var sums: Array[float] = [0.0, 0.0, 0.0, 0.0]
	var counts: Array[int] = [0, 0, 0, 0]
	var w := image.get_width()
	var h := image.get_height()
	for y in h:
		for x in w:
			var p := image.get_pixel(x, y)
			if absf(p.r - BACKGROUND.r) + absf(p.g - BACKGROUND.g) + absf(p.b - BACKGROUND.b) < 0.1:
				continue
			var u := float(x) / w - 0.5
			var v := float(y) / h - 0.5
			var region := (0 if v > 0.0 else 1) if absf(v) >= absf(u) else (2 if u < 0.0 else 3)
			sums[region] += p.get_luminance()
			counts[region] += 1
	var means: Array[float] = []
	for i in 4:
		means.append(sums[i] / counts[i] if counts[i] > 0 else -1.0)
	return means

func run() -> void:
	if DisplayServer.get_name() == "headless":
		push_error("lot_edge_lighting_test requires GPU rendering")
		quit(1)
		return
	# No cloud deck: the project's default coverage over an empty shape map shades the sun out.
	RenderingServer.global_shader_parameter_set("weather_clouds", Vector4(0.0, 0.0, 0.0, 1.2))
	var viewport := SubViewport.new()
	viewport.size = Vector2i(320, 320)
	viewport.own_world_3d = true
	viewport.render_target_update_mode = SubViewport.UPDATE_ALWAYS
	root.add_child(viewport)
	var world := WorldEnvironment.new()
	world.environment = Environment.new()
	world.environment.background_mode = Environment.BG_COLOR
	world.environment.background_color = BACKGROUND
	world.environment.ambient_light_source = Environment.AMBIENT_SOURCE_COLOR
	world.environment.ambient_light_color = Color(0.65, 0.75, 1.0)
	world.environment.ambient_light_energy = 0.2
	world.environment.tonemap_mode = Environment.TONE_MAPPER_LINEAR
	viewport.add_child(world)
	var rig := Node3D.new()
	viewport.add_child(rig)
	var camera := Camera3D.new()
	camera.fov = 40.0
	rig.add_child(camera)
	camera.look_at_from_position(Vector3(0.0, 5.0, 9.0), Vector3.ZERO)
	# A low sun from the camera's front left: it lights the near and left kerbs' outer faces and
	# the far and right kerbs' paving-side faces.
	var sun := DirectionalLight3D.new()
	rig.add_child(sun)
	sun.look_at_from_position(Vector3(-6.0, 4.0, 6.0), Vector3.ZERO)
	var rows := island_rows()
	expect(rows.size() >= 4 * 16, "the island has a kerb on every side: %d floats" % rows.size())
	var edges := MultiMeshInstance3D.new()
	edges.multimesh = MultiMesh.new()
	edges.multimesh.transform_format = MultiMesh.TRANSFORM_3D
	edges.multimesh.use_custom_data = true
	edges.multimesh.mesh = Materials.lot_edge_mesh()
	edges.multimesh.instance_count = rows.size() / 16
	edges.multimesh.buffer = rows
	viewport.add_child(edges)
	var views: Array = []
	for quarter in 4:
		rig.rotation = Vector3(0.0, quarter * PI * 0.5, 0.0)
		await settle()
		var image := viewport.get_texture().get_image()
		# METRUM_LOT_EDGE_STILLS names a folder for the four frames (review stills, not a gate).
		var stills := OS.get_environment("METRUM_LOT_EDGE_STILLS")
		if not stills.is_empty():
			image.save_png(stills.path_join("lot_edge_quarter_%d.png" % quarter))
		var means := region_means(image)
		print("LOT_EDGE_LIGHT quarter=", quarter, " near=%.3f far=%.3f left=%.3f right=%.3f" % means)
		expect(not means.has(-1.0), "every region shows a kerb: %s" % [means])
		views.append(means)
	for region in 4:
		var low := INF
		var high := -INF
		for means: Array in views:
			low = minf(low, means[region])
			high = maxf(high, means[region])
		print("LOT_EDGE_LIGHT region=", region, " spread=%.3f" % (high - low))
		expect(high - low < TOLERANCE, "region %d's kerb brightness depends on its direction: %.3f to %.3f" % [region, low, high])
	viewport.queue_free()
	await process_frame
	quit(1 if failures > 0 else 0)
