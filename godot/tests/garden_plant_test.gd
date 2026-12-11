# SPDX-License-Identifier: GPL-3.0-or-later

## Garden and yard plants (`VEG-41`) on a real GPU, on the synthetic fixture family of
## tools/garden_fixture.py (tests/fixtures/garden): each tier's cards are a flat colour of their
## own (red, green, blue, yellow from LOD0), so the colours a plant draws name the tiers it draws.
##
## It checks the catalogue's mirrors (TreeSpecies.GARDEN_MEMBERS, garden.json, the bush variant
## count and the fine tier's range); the merged mesh (two surfaces, every tier's vertices, CUSTOM0
## on each) and the far mesh (the last tier alone); that a plant at stated distances draws its
## stated tier alone, two tiers inside a switch's dissolve and nothing past its range; that the far
## mesh beyond the member's reach draws what the merged mesh draws there; and that the shared wind
## moves the plant close up. The stream layer's choice of the far mesh is Rust's
## (stream/layers/vegetation/garden_tests.rs).
##
## Then every real member imported into GARDEN_MODEL_DIR (round V41c): at a distance inside each
## tier's own band the merged mesh draws what that tier alone draws (a copy of the merged mesh
## whose other tiers never draw), the far mesh past the reach draws the same, nothing is drawn past
## the member's range, and a reserved slot's meshes have no surface.
extends SceneTree

const Species = preload("res://scripts/renderers/tree_species.gd")
const Vegetation = preload("res://scripts/renderers/vegetation.gd")

const FIXTURE_DIR := "res://tests/fixtures/garden/"
# testi_puu: 5 m, four tiers taking over at 150, 50 and 12 px: 23.5, 70.4 and 293.2 m; the last
# hands over at min(1,759, 420) / 1.2 = 350 m and is gone at 420 m.
const TREE := 1
const VIEWPORT_PX := 192
# Distances from the plant's origin to the camera, and the tiers drawn there: one alone, or two
# inside a switch's dissolve ([23.5, 28.1] and [293.2, 351.8] m).
const SHOTS := [[12.0, [0]], [25.8, [0, 1]], [45.0, [1]], [150.0, [2]], [322.0, [2, 3]],
	[365.0, [3]], [430.0, []]]
# A tier drawn alone: every other tier's colour under this share of the plant's pixels. A tier in
# a dissolve: at least this share each.
const STRAY_MAX := 0.01
const SHARE_MIN := 0.2
# The distances whose frames METRUM_GARDEN_STILLS keeps: close, in each dissolve, and far.
const STILL_SHOTS := [12.0, 25.8, 322.0, 365.0]
const CAMERA_HEIGHT_M := 2.5
const LUMINANCE_STEP := 0.02
# Off the origin, where the shared sway's phase is not a zero crossing.
const WIND_ORIGIN := Vector3(7.3, 0.0, -3.1)
const WIND_MOVED_MIN := 0.01
# A real member's tier drawn alone: at most this share of the plant's pixels differ from the
# tier's own frame. The nearest a tier-alone shot stands to the camera's height.
const TIER_DIFF_MAX := 0.01
const NEAREST_SHOT_M := 3.0

var _failures := 0
var _viewport: SubViewport
var _camera: Camera3D
var _holder: Node3D
# Where the plant stands: the wind's phase is a function of it, held still by wind_speed zero.
var _origin := Vector3.ZERO

func _initialize() -> void:
	call_deferred("_run")

func _expect(condition: bool, message: String) -> void:
	if not condition:
		_failures += 1
		push_error(message)

func _check_mirrors() -> void:
	var names: Array[String] = []
	for member: Dictionary in Species.garden_info(Species.GARDEN_MODEL_DIR).members:
		names.append(String(member.name))
	_expect(names == Species.GARDEN_MEMBERS,
		"GARDEN_MEMBERS %s must list garden.json's members %s in order" % [Species.GARDEN_MEMBERS, names])
	_expect(Species.VARIANT_COUNTS[Species.BUSH] == Species.GARDEN_FIRST_VARIANT + names.size(),
		"the bush variants must end with the garden members")
	_expect(Species.GARDEN_RANGE_M == Vegetation.BUSH_RANGE_M,
		"a garden plant's range is the fine tier's, BUSH_RANGE_M")
	var members: Array = Species.garden_info(Species.GARDEN_MODEL_DIR).members
	for index in range(members.size()):
		if members[index].get("reserved", false):
			var meshes := Species.garden_meshes(Species.GARDEN_MODEL_DIR, index)
			_expect(meshes[0].get_surface_count() == 0 and meshes[1].get_surface_count() == 0,
				"the reserved slot %s must draw nothing" % members[index].name)
			_expect(Species.garden_range_m(members[index]) == 0.0, "a reserved slot has no range")

func _vertices(mesh: Mesh, surface: int) -> int:
	return (mesh.surface_get_arrays(surface)[Mesh.ARRAY_VERTEX] as PackedVector3Array).size()

func _check_meshes() -> void:
	var info := Species.garden_info(FIXTURE_DIR)
	for index in range(info.members.size()):
		var member: Dictionary = info.members[index]
		var tiers: Array = member.tiers
		var sums := [0, 0]
		var last := [0, 0]
		for n in range(tiers.size()):
			var scene: Node = (load(FIXTURE_DIR + String(tiers[n].file)) as PackedScene).instantiate()
			var source: Mesh = (scene.find_children("*", "MeshInstance3D", true, false)[0] as MeshInstance3D).mesh
			scene.free()
			for surface in range(source.get_surface_count()):
				var slot := 1 if source.surface_get_material(surface).resource_name.ends_with("_cutout") else 0
				sums[slot] += _vertices(source, surface)
				if n == tiers.size() - 1:
					last[slot] += _vertices(source, surface)
		var meshes := Species.garden_meshes(FIXTURE_DIR, index)
		for which in range(2):
			var mesh: ArrayMesh = meshes[which]
			var expected: Array = sums if which == 0 else last
			_expect(mesh.get_surface_count() == 2, "%s: two surfaces, one per material" % member.name)
			for surface in range(mesh.get_surface_count()):
				_expect(_vertices(mesh, surface) == expected[surface], "%s mesh %d surface %d: %d vertices, not %d"
					% [member.name, which, surface, _vertices(mesh, surface), expected[surface]])
				_expect(mesh.surface_get_format(surface) & Mesh.ARRAY_FORMAT_CUSTOM0 != 0,
					"%s: CUSTOM0 carries each vertex's tier" % member.name)
		var switches := Species.garden_switches_m(member)
		for n in range(1, switches.size()):
			_expect(switches[n].x > switches[n - 1].x * Species.GARDEN_FADE,
				"%s: tier %d's switch must follow the previous one's dissolve" % [member.name, n])
		print("garden_plant %s: merged %s vertices, far %s, switches %s, reach %.1f m, range %.1f m"
			% [member.name, sums, last, switches, Species.garden_near_reach_m(member),
				Species.garden_range_m(member)])

## Wind held at one phase, as vegetation_wind_gate_test: `wind_speed` zero leaves the offset a
## fixed function of position.
func _set_wind(strength: float) -> void:
	for material in Species._garden_material_list:
		material.set_shader_parameter("wind_strength", strength)
		material.set_shader_parameter("wind_speed", 0.0)

func _show(mesh: Mesh) -> void:
	for child in _holder.get_children():
		child.free()
	var instance := MultiMesh.new()
	instance.transform_format = MultiMesh.TRANSFORM_3D
	instance.use_colors = true
	instance.mesh = mesh
	instance.instance_count = 1
	instance.set_instance_transform(0, Transform3D(Basis(), _origin))
	instance.set_instance_color(0, Color.WHITE)
	var node := MultiMeshInstance3D.new()
	node.multimesh = instance
	_holder.add_child(node)

## The camera `distance_m` from the plant's origin, its field of view fitted to the plant.
func _place(distance_m: float) -> void:
	var across := sqrt(distance_m * distance_m - CAMERA_HEIGHT_M * CAMERA_HEIGHT_M)
	_camera.position = _origin + Vector3(0.0, CAMERA_HEIGHT_M, across)
	_camera.fov = maxf(rad_to_deg(2.0 * atan(3.5 / across)), 1.0)
	_camera.look_at(_origin + Vector3(0.0, CAMERA_HEIGHT_M, 0.0), Vector3.UP)

## Per tier, the pixels of its colour; and every pixel's luminance.
func _frame() -> Array:
	await process_frame
	await process_frame
	await RenderingServer.frame_post_draw
	var image := _viewport.get_texture().get_image()
	var counts := [0, 0, 0, 0]
	# Luminance of the plant's pixels, -1 for the magenta background.
	var luminance := PackedFloat32Array()
	for y in range(image.get_height()):
		for x in range(image.get_width()):
			var c := image.get_pixel(x, y)
			var background := c.r > 0.5 and c.b > 0.5 and c.g < 0.3
			luminance.append(-1.0 if background else c.r * 0.2126 + c.g * 0.7152 + c.b * 0.0722)
			# Background is magenta; the stem's brown (120, 90, 60) fails every test.
			if c.r > 2.5 * c.g and c.r > 2.5 * c.b:
				counts[0] += 1
			elif c.g > 2.5 * c.r and c.g > 2.5 * c.b:
				counts[1] += 1
			elif c.b > 2.5 * c.r and c.b > 2.5 * c.g and c.r < 0.3:
				counts[2] += 1
			elif c.r > 2.5 * c.b and c.g > 2.5 * c.b and minf(c.r, c.g) > 0.6 * maxf(c.r, c.g):
				counts[3] += 1
	return [counts, luminance]

## With METRUM_GARDEN_STILLS naming a folder, the frame of each STILL_SHOTS distance is written
## there for a review (`VEG-41`'s stills of the fixture); the test reads nothing back.
func _keep_still(distance_m: float) -> void:
	var folder := OS.get_environment("METRUM_GARDEN_STILLS")
	if folder.is_empty() or not distance_m in STILL_SHOTS:
		return
	_viewport.get_texture().get_image().save_png(folder.path_join("garden_%03dm.png" % int(distance_m)))

func _check_tiers(meshes: Array) -> void:
	_set_wind(0.0)
	for shot: Array in SHOTS:
		var distance_m: float = shot[0]
		var drawn: Array = shot[1]
		_show(meshes[0])
		_place(distance_m)
		var counts: Array = (await _frame())[0]
		_keep_still(distance_m)
		var total: int = counts[0] + counts[1] + counts[2] + counts[3]
		print("garden_plant at %.1f m: tier pixels %s" % [distance_m, counts])
		if drawn.is_empty():
			_expect(total == 0, "past its range at %.1f m the plant must draw nothing, got %s" % [distance_m, counts])
			continue
		for tier in range(4):
			var share := float(counts[tier]) / maxf(float(total), 1.0)
			if tier in drawn:
				var least := 1.0 - STRAY_MAX if drawn.size() == 1 else SHARE_MIN
				_expect(share >= least, "at %.1f m tier %d must draw %.2f or more, got %.3f (%s)"
					% [distance_m, tier, least, share, counts])
			else:
				_expect(share <= STRAY_MAX, "at %.1f m tier %d must not draw, got %.3f (%s)"
					% [distance_m, tier, share, counts])
		# Beyond the member's reach the stream layer draws the far mesh: it must draw the same.
		if distance_m > Species.garden_near_reach_m(Species.garden_info(FIXTURE_DIR).members[TREE]):
			_show(meshes[1])
			var far: Array = (await _frame())[0]
			_expect(far == counts, "the far mesh at %.1f m must draw what the merged one does: %s, not %s"
				% [distance_m, far, counts])

## The shared sway moves the plant close up: the share of the plant's pixels (in either frame)
## whose luminance one frame of wind changes, vegetation_wind_gate_test's measure, against the
## same measure between two still frames, which must be zero. The fixture's cards are flat colours
## with sway weights up to 0.25 at the crown's top, so only their edges can change: a few percent.
func _check_wind(meshes: Array) -> void:
	_origin = WIND_ORIGIN
	_show(meshes[0])
	_place(12.0)
	_set_wind(0.0)
	var still: PackedFloat32Array = (await _frame())[1]
	var again: PackedFloat32Array = (await _frame())[1]
	_set_wind(1.0)
	var blown: PackedFloat32Array = (await _frame())[1]
	var noise := _moved(still, again)
	var share := _moved(still, blown)
	print("garden_plant wind at 12 m: %.4f of the plant's pixels moved, %.4f between still frames"
		% [share, noise])
	_expect(noise == 0.0, "two still frames must be equal, got %.4f moved" % noise)
	_expect(share >= WIND_MOVED_MIN, "the shared wind must move a garden plant close up, got %.4f" % share)

func _moved(a: PackedFloat32Array, b: PackedFloat32Array) -> float:
	var plant := 0
	var moved := 0
	for i in range(a.size()):
		if a[i] >= 0.0 or b[i] >= 0.0:
			plant += 1
			if absf(a[i] - b[i]) > LUMINANCE_STEP:
				moved += 1
	return float(moved) / maxf(float(plant), 1.0)

## A copy of the merged mesh `merged` in which tier `tier` is drawn whole at any distance and every
## other tier never: its CUSTOM0 (tier, begin, end, 0) rewritten per vertex.
func _tier_alone(merged: ArrayMesh, tier: int) -> ArrayMesh:
	var mesh := ArrayMesh.new()
	for surface in range(merged.get_surface_count()):
		var arrays := merged.surface_get_arrays(surface)
		var custom: PackedFloat32Array = arrays[Mesh.ARRAY_CUSTOM0]
		for i in range(0, custom.size(), 4):
			var mine := int(custom[i]) == tier
			custom[i + 1] = 0.0 if mine else 1.0e6
			custom[i + 2] = 1.0e6
		arrays[Mesh.ARRAY_CUSTOM0] = custom
		mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays, [], {},
			Mesh.ARRAY_CUSTOM_RGBA_FLOAT << Mesh.ARRAY_FORMAT_CUSTOM0_SHIFT)
		mesh.surface_set_material(surface, merged.surface_get_material(surface))
	return mesh

## The share of plant pixels (in either frame) whose luminance differs between `a` and `b`, and
## the plant pixels of `a`.
func _differ(a: PackedFloat32Array, b: PackedFloat32Array) -> Array:
	var plant := 0
	for value in a:
		plant += int(value >= 0.0)
	return [_moved(a, b), plant]

## A real member of GARDEN_MODEL_DIR: each tier alone in the middle of its own band (geometric,
## from the end of the switch before it or NEAREST_SHOT_M to its own hand-over), the far mesh
## past the reach, nothing past the range.
func _check_member(index: int) -> void:
	_origin = Vector3.ZERO
	_set_wind(0.0)
	var member: Dictionary = Species.garden_info(Species.GARDEN_MODEL_DIR).members[index]
	var meshes := Species.garden_meshes(Species.GARDEN_MODEL_DIR, index)
	var switches := Species.garden_switches_m(member)
	var reach := Species.garden_near_reach_m(member)
	for tier in range(switches.size()):
		var near := maxf(switches[tier].x * Species.GARDEN_FADE, NEAREST_SHOT_M)
		var distance_m := sqrt(near * switches[tier].y)
		_show(meshes[0])
		_place(distance_m)
		var merged: PackedFloat32Array = (await _frame())[1]
		_show(_tier_alone(meshes[0], tier))
		var alone: PackedFloat32Array = (await _frame())[1]
		var got := _differ(merged, alone)
		print("garden_plant %s tier %d alone at %.1f m: %d plant pixels, %.4f differ from the tier's own"
			% [member.name, tier, distance_m, got[1], got[0]])
		_expect(got[1] > 0 and got[0] <= TIER_DIFF_MAX, "%s at %.1f m must draw tier %d alone: %s"
			% [member.name, distance_m, tier, got])
		if distance_m > reach:
			_show(meshes[1])
			var far: PackedFloat32Array = (await _frame())[1]
			_expect(_moved(merged, far) == 0.0, "%s: the far mesh at %.1f m must draw what the merged one does"
				% [member.name, distance_m])
	var beyond := Species.garden_range_m(member) + 10.0
	_show(meshes[0])
	_place(beyond)
	var past: PackedFloat32Array = (await _frame())[1]
	var drawn: int = _differ(past, past)[1]
	print("garden_plant %s: last drawn at %.1f m, %d pixels at %.1f m" % [member.name,
		Species.garden_range_m(member), drawn, beyond])
	_expect(drawn == 0, "%s must draw nothing past its range at %.1f m" % [member.name, beyond])

func _run() -> void:
	_check_mirrors()
	_check_meshes()
	if DisplayServer.get_name() == "headless":
		push_error("This test draws its tiers; the dummy renderer draws no pixels.")
		quit(2)
		return
	_viewport = SubViewport.new()
	_viewport.size = Vector2i(VIEWPORT_PX, VIEWPORT_PX)
	_viewport.own_world_3d = true
	_viewport.render_target_update_mode = SubViewport.UPDATE_ALWAYS
	root.add_child(_viewport)
	var environment := Environment.new()
	environment.background_mode = Environment.BG_COLOR
	environment.background_color = Color(1.0, 0.0, 1.0)
	environment.ambient_light_source = Environment.AMBIENT_SOURCE_COLOR
	environment.ambient_light_color = Color.WHITE
	environment.ambient_light_energy = 0.6
	var world_environment := WorldEnvironment.new()
	world_environment.environment = environment
	_viewport.add_child(world_environment)
	var light := DirectionalLight3D.new()
	light.rotation_degrees = Vector3(-42.0, 35.0, 0.0)
	_viewport.add_child(light)
	_camera = Camera3D.new()
	_camera.far = 2000.0
	_viewport.add_child(_camera)
	_camera.current = true
	_holder = Node3D.new()
	_viewport.add_child(_holder)
	var meshes := Species.garden_meshes(FIXTURE_DIR, TREE)
	await _check_tiers(meshes)
	await _check_wind(meshes)
	var members: Array = Species.garden_info(Species.GARDEN_MODEL_DIR).members
	for index in range(members.size()):
		if not members[index].get("reserved", false):
			await _check_member(index)
	_viewport.queue_free()
	await process_frame
	print("Garden plant tests: %d failures" % _failures)
	quit(0 if _failures == 0 else 1)
