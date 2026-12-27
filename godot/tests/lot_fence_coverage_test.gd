# SPDX-License-Identifier: GPL-3.0-or-later

## Rendered regression for the fence's chain link (`PARCEL-13` round P13w, docs/parcels.md
## 21.32): a wall of the fence test pack's bay cutout surfaces, tiled edge to edge so every pixel
## of a 1080-line, 60 degree view looks through chain link, seen square at 10, 25, 60 and 150 m,
## still and moved by a third of a pixel. The share of pixels the mesh covers must stay at the
## tile's coverage (the manifest's 17.97 %) at every distance with the cutout's far rule
## (`building_windows.gdshader` `WINDOW_SCREEN_DOOR`), and the screen-door veil must not change
## when the camera moves once a diamond spans under a pixel. The plain alpha test (today's for
## every other cutout material) and the engine's alpha hash are measured beside it for the
## record. Prints a `FENCE_COVERAGE` line a case.
extends SceneTree

const BuildingMeshes := preload("res://scripts/renderers/building_meshes.gd")
const WindowMaterials := preload("res://scripts/renderers/window_materials.gd")
const FenceTest := preload("res://tests/lot_fence_test.gd")
const LotFences := preload("res://scripts/renderers/lot_fences.gd")
const PANEL := "verkkoaita-fence/assets/prop.boundary.verkkoaita_panel/verkkoaita_panel_lod0.glb"
const BACKGROUND := Color(1.0, 0.0, 1.0)
const SIZE := Vector2i(1440, 1080)
const DISTANCES: Array[float] = [10.0, 25.0, 60.0, 150.0]
# The manifest's `[prop.line.cutout]`: coverage, and texels a diamond (cell_m x texels_per_m).
const COVERAGE := 0.1797
const DIAMOND_TEXELS := 0.0694 * 460.8
var failures := 0

func _initialize() -> void:
	call_deferred("run")

func expect(condition: bool, message: String) -> void:
	if not condition:
		failures += 1
		push_error(message)

func settle(frames: int = 4) -> void:
	for frame in frames:
		await process_frame
		await RenderingServer.frame_post_draw

# Whether each pixel of the image's centre shows the wall (not the background), as bytes.
func covered(image: Image) -> PackedByteArray:
	var out := PackedByteArray()
	var x0 := image.get_width() / 4
	var y0 := image.get_height() / 4
	for y in range(y0, image.get_height() - y0):
		for x in range(x0, image.get_width() - x0):
			var p := image.get_pixel(x, y)
			out.append(1 if absf(p.r - BACKGROUND.r) + absf(p.g - BACKGROUND.g) + absf(p.b - BACKGROUND.b) > 0.3 else 0)
	return out

func share(mask: PackedByteArray) -> float:
	var n := 0
	for v in mask:
		n += v
	return float(n) / mask.size()

func changed(a: PackedByteArray, b: PackedByteArray) -> float:
	var n := 0
	for i in a.size():
		n += 1 if a[i] != b[i] else 0
	return float(n) / a.size()

func run() -> void:
	if DisplayServer.get_name() == "headless":
		push_error("lot_fence_coverage_test requires GPU rendering")
		quit(1)
		return
	RenderingServer.global_shader_parameter_set("weather_clouds", Vector4(0.0, 0.0, 0.0, 1.2))
	var source := BuildingMeshes.new().load_mesh(FenceTest.copied_fence_pack().path_join(PANEL))
	expect(source != null, "the bay's model loads")
	if source == null:
		quit(1)
		return
	# The cutout surface alone, its own bounds the wall's step.
	var cut := -1
	for surface in source.get_surface_count():
		var m := source.surface_get_material(surface) as BaseMaterial3D
		if m != null and m.transparency == BaseMaterial3D.TRANSPARENCY_ALPHA_SCISSOR:
			cut = surface
	expect(cut >= 0, "the bay has a cutout surface")
	var arrays := source.surface_get_arrays(cut)
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	var low := Vector3.INF
	var high := -Vector3.INF
	for v: Vector3 in arrays[Mesh.ARRAY_VERTEX]:
		low = low.min(v)
		high = high.max(v)
	var step := Vector2(high.x - low.x, high.y - low.y)
	# Unshaded, so a covered pixel is the wire's colour whatever the light.
	var loaded := source.surface_get_material(cut) as BaseMaterial3D
	var raw := (loaded.albedo_texture as Texture2D).get_image()
	print("FENCE_COVERAGE loaded albedo %dx%d mipmaps=%s" % [raw.get_width(), raw.get_height(), raw.has_mipmaps()])
	# As the fence renderer draws it: the maps mipmapped.
	var authored := LotFences.mipmapped(loaded)
	var flat := authored.duplicate() as BaseMaterial3D
	flat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	var hashed := flat.duplicate() as BaseMaterial3D
	hashed.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA_HASH
	var materials := {
		"plain": WindowMaterials.create(flat),
		"rule": WindowMaterials.create(flat, false, WindowMaterials.DEFAULT_BRIGHTNESS, Vector2.ZERO, false, false,
			Vector2.ZERO, Vector2(COVERAGE, DIAMOND_TEXELS)),
		"hash": WindowMaterials.create(hashed),
	}
	expect(String(materials["rule"].shader.code).contains("#define WINDOW_SCREEN_DOOR"), "the rule's material")
	expect(not String(materials["plain"].shader.code).contains("#define WINDOW_SCREEN_DOOR"),
		"a cutout material without facts takes no far rule")
	var viewport := SubViewport.new()
	viewport.size = SIZE
	viewport.own_world_3d = true
	viewport.render_target_update_mode = SubViewport.UPDATE_ALWAYS
	root.add_child(viewport)
	var world := WorldEnvironment.new()
	world.environment = Environment.new()
	world.environment.background_mode = Environment.BG_COLOR
	world.environment.background_color = BACKGROUND
	world.environment.tonemap_mode = Environment.TONE_MAPPER_LINEAR
	viewport.add_child(world)
	var camera := Camera3D.new()
	camera.fov = 60.0
	camera.far = 1000.0
	viewport.add_child(camera)
	var wall := MultiMeshInstance3D.new()
	wall.multimesh = MultiMesh.new()
	wall.multimesh.transform_format = MultiMesh.TRANSFORM_3D
	wall.multimesh.mesh = mesh
	viewport.add_child(wall)
	var stills := OS.get_environment("METRUM_FENCE_COVERAGE_STILLS")
	for distance in DISTANCES:
		# Enough tiles to fill the view with a margin.
		var half := Vector2(1.2 * distance, 0.9 * distance)
		var nx := int(ceil(2.0 * half.x / step.x)) + 1
		var ny := int(ceil(2.0 * half.y / step.y)) + 1
		wall.multimesh.instance_count = nx * ny
		for j in ny:
			for i in nx:
				var at := Vector3(-half.x + i * step.x - low.x, -half.y + j * step.y - low.y, 0.0)
				wall.multimesh.set_instance_transform(j * nx + i, Transform3D(Basis.IDENTITY, at))
		# A third of a pixel at this distance, sideways.
		var pixel := 2.0 * tan(deg_to_rad(30.0)) * distance / SIZE.y
		for name: String in materials:
			wall.material_override = materials[name]
			camera.position = Vector3(0.0, 0.0, distance)
			await settle()
			var image := viewport.get_texture().get_image()
			if not stills.is_empty():
				image.save_png(stills.path_join("fence_%s_%dm.png" % [name, int(distance)]))
			var still := covered(image)
			camera.position = Vector3(pixel / 3.0, 0.0, distance)
			await settle()
			var moved := covered(viewport.get_texture().get_image())
			var a := share(still)
			var flicker := changed(still, moved)
			print("FENCE_COVERAGE material=%s distance=%d coverage=%.4f moved_coverage=%.4f changed=%.4f" % [
				name, int(distance), a, share(moved), flicker])
			if name == "rule":
				expect(absf(a - COVERAGE) <= 0.25 * COVERAGE,
					"the chain link covers %.4f at %d m, the tile %.4f" % [a, int(distance), COVERAGE])
				if distance >= 150.0:
					expect(flicker <= 0.01, "the far veil is steady under a moving camera: %.4f changed" % flicker)
			elif name == "plain" and distance >= 60.0:
				# Today's alpha test cuts the mip-averaged wire away (the reason for the rule).
				expect(a < 0.5 * COVERAGE, "the plain alpha test fades out at %d m: %.4f" % [int(distance), a])
	viewport.queue_free()
	await process_frame
	quit(1 if failures > 0 else 0)
