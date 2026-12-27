# SPDX-License-Identifier: GPL-3.0-or-later

## What an asset says about its windows (`RENDER-118`), on a model written and loaded as a pack's:
## each word gives a look of its own, and glass with a modelled interior behind it is left alone.
## Requires a real renderer.
extends SceneTree

const BuildingLods := preload("res://scripts/renderers/building_lods.gd")
const BuildingMeshes := preload("res://scripts/renderers/building_meshes.gd")
const Windows := preload("res://scripts/renderers/window_materials.gd")
const HOME := Color(4, 24.5, 6, 1)
const BUSINESS := Color(4, 24.5, 6, 3)
const DAY := Vector2(13, 45)
const NIGHT := Vector2(22, -20)

var _failures := 0
var _viewport: SubViewport
var _batch: MultiMeshInstance3D
var _sun: DirectionalLight3D


func _expect(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		push_error(what)


func _initialize() -> void:
	call_deferred("_run")


func _run() -> void:
	if DisplayServer.get_name() == "headless":
		push_error("window_interior_test needs GPU rendering; run without --headless")
		quit(1)
		return
	_build_view()
	# The clouds dim the sun on every surface of the game; the authored materials know none.
	RenderingServer.global_shader_parameter_set("weather_clouds", Vector4(0, 0, 0, 1.2))
	var path := OS.get_user_data_dir().path_join("window_interior_fixture.glb")
	_write_fixture(path)
	var authored: Mesh = BuildingMeshes.new().load_mesh(path)
	var lods := BuildingLods.new()
	var meshes := {}
	for word in Windows.INTERIORS:
		meshes[word] = lods._converted(BuildingMeshes.new().load_mesh(path), 3.0, word)
	# The window with a mask, on the left, shows what the word says.
	var night := {}
	for word in Windows.INTERIORS:
		night[word] = await _shot(meshes[word], NIGHT, BUSINESS)
	for word in ["home", "office", "hall", "none"]:
		_expect(_difference(night[""], night[word], 0) > 0.01, "'%s' has a look of its own" % word)
	_expect(_difference(night[""], night["shop"], 0) == 0.0, "a business is a shop where the asset does not say")
	var homes := await _shot(meshes[""], NIGHT, HOME)
	_expect(_difference(homes, await _shot(meshes["home"], NIGHT, HOME), 0) == 0.0, "a residence is a home where the asset does not say")
	_expect(_spread(night["none"], 0) < 0.02 and _spread(night["shop"], 0) > 0.05, "'none' is an even pane")
	# The clear glass on the right, with a red room modelled behind it, is drawn as authored.
	for clock: Vector2 in [DAY, NIGHT]:
		var source := await _shot(authored, clock, BUSINESS)
		for word in Windows.INTERIORS:
			var drawn := await _shot(meshes[word], clock, BUSINESS)
			var off := _difference(source, drawn, 1)
			print("own interior, %02d h, '%s': %.4f off the authored materials" % [int(clock.x), word, off])
			_expect(off < 0.02, "a modelled interior is drawn as authored")
		var pixel := source.get_pixel(88, 40)
		_expect(pixel.r > pixel.b * 1.5, "the modelled room is seen through the glass")
	# Its lamp, painted in a colour, shines as painted in the building's hours.
	var lamp_day := (await _shot(meshes[""], DAY, BUSINESS)).get_pixel(88, 13).get_luminance()
	for word in Windows.INTERIORS:
		var lamp: float = night[word].get_pixel(88, 13).get_luminance()
		print("own lamp, '%s': %.3f at night, %.3f by day" % [word, lamp, lamp_day])
		_expect(lamp > night[word].get_pixel(88, 40).get_luminance() + 0.2, "a lamp of the modelled room is lit at night")
		_expect(is_equal_approx(lamp, night[""].get_pixel(88, 13).get_luminance()), "and the same whatever the word")
	lods.free()
	meshes.clear()
	authored = null
	_viewport.free()
	for i in 3:
		await process_frame
	DirAccess.remove_absolute(path)
	print("window_interior_test: %s" % ("PASS" if _failures == 0 else "FAIL"))
	quit(_failures)


func _build_view() -> void:
	_viewport = SubViewport.new()
	_viewport.size = Vector2i(128, 64)
	_viewport.own_world_3d = true
	_viewport.render_target_update_mode = SubViewport.UPDATE_ALWAYS
	root.add_child(_viewport)
	var world := WorldEnvironment.new()
	world.environment = Environment.new()
	world.environment.background_mode = Environment.BG_COLOR
	world.environment.background_color = Color.BLACK
	world.environment.ambient_light_source = Environment.AMBIENT_SOURCE_COLOR
	world.environment.ambient_light_color = Color.WHITE
	_viewport.add_child(world)
	_sun = DirectionalLight3D.new()
	_sun.rotation_degrees = Vector3(-30, 20, 0)
	_viewport.add_child(_sun)
	var camera := Camera3D.new()
	camera.position = Vector3(0, 1.5, 4)
	camera.fov = 40
	_viewport.add_child(camera)
	camera.current = true
	_batch = MultiMeshInstance3D.new()
	_viewport.add_child(_batch)


# A masked window, 2.6 m wide, beside a pane of clear glass with a red room and its lamp behind it.
func _write_fixture(path: String) -> void:
	var mask := Image.create(4, 4, false, Image.FORMAT_RGB8)
	mask.fill(Color.WHITE)
	var window := StandardMaterial3D.new()
	window.albedo_color = Color(0.1, 0.1, 0.1)
	window.emission_enabled = true
	window.emission_texture = ImageTexture.create_from_image(mask)
	var glass := StandardMaterial3D.new()
	glass.albedo_color = Color(0.6, 0.7, 0.8, 0.2)
	glass.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	glass.roughness = 0.4
	var wall := StandardMaterial3D.new()
	wall.albedo_color = Color(0.8, 0.1, 0.1)
	wall.roughness = 1.0
	var paint := Image.create(4, 4, false, Image.FORMAT_RGB8)
	paint.fill(Color(1.0, 0.85, 0.6))
	var lamp := StandardMaterial3D.new()
	lamp.albedo_color = Color.BLACK
	lamp.emission_enabled = true
	lamp.emission_texture = ImageTexture.create_from_image(paint)
	var scene := Node3D.new()
	for part: Array in [[window, Vector3(-1.4, 1.5, 0)], [glass, Vector3(1.4, 1.5, 0)], [wall, Vector3(1.4, 1.5, -1)], [lamp, Vector3(1.4, 2.55, -0.9)]]:
		var quad := QuadMesh.new()
		quad.size = Vector2(1.0, 0.3) if part[0] == lamp else Vector2(2.6, 2.4)
		quad.material = part[0]
		var node := MeshInstance3D.new()
		node.mesh = quad
		node.position = part[1]
		scene.add_child(node)
		node.owner = scene
	var document := GLTFDocument.new()
	var state := GLTFState.new()
	_expect(document.append_from_scene(scene, state) == OK and document.write_to_filesystem(state, path) == OK, "the fixture is written")
	scene.free()


func _shot(mesh: Mesh, clock: Vector2, schedule: Color) -> Image:
	RenderingServer.global_shader_parameter_set("scene_window_clock", clock)
	_sun.light_energy = 1.0 if clock.y > 0.0 else 0.05
	var multimesh := MultiMesh.new()
	multimesh.transform_format = MultiMesh.TRANSFORM_3D
	multimesh.use_custom_data = true
	multimesh.mesh = mesh
	multimesh.instance_count = 1
	multimesh.set_instance_transform(0, Transform3D.IDENTITY)
	multimesh.set_instance_custom_data(0, schedule)
	_batch.multimesh = multimesh
	for i in 3:
		await process_frame
	await RenderingServer.frame_post_draw
	return _viewport.get_texture().get_image()


# The mean difference of two pictures in their left (0) or right (1) half, below the lamp.
func _difference(a: Image, b: Image, half: int) -> float:
	var sum := 0.0
	for y in range(24, 64):
		for x in range(half * 64, half * 64 + 64):
			var off := a.get_pixel(x, y) - b.get_pixel(x, y)
			sum += absf(off.r) + absf(off.g) + absf(off.b)
	return sum / (40 * 64 * 3)


# How far the brightest and darkest points of the pane in one half are apart.
func _spread(image: Image, half: int) -> float:
	var low := 1.0
	var high := 0.0
	for y in range(20, 44):
		for x in range(half * 64 + 20, half * 64 + 50):
			var light := image.get_pixel(x, y).get_luminance()
			low = minf(low, light)
			high = maxf(high, light)
	return high - low
