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
## the member's range, and a reserved slot's meshes have no surface. And the colour each real member
## draws at its LOD0 distance, lit by the test's sun and a sky that the leaves reflect: green, the
## hue of its leaf cells' colour, and almost no blue-grey pixel (the sky's reflection on leaves
## whose crown normal faces away from the viewer painted them blue-grey before round V41c's fix).
##
## Round V41b: each real tree member's far tier (the coarse batch's mesh) draws at 430 m, 800 m and
## its 2 px distance less 10 m and nothing at its 2 px distance plus 10 %; in the handover band the
## near batch's far mesh and the far tier together draw what the last tier drawn whole draws; the
## middle mesh draws what the merged mesh draws in its band. And the census of the cost table's
## garden street at 30, 100, 300, 600 and 1,200 m from the engine's counters.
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
# A real member's colour at LOD0 in the game's daylight, from the sun's side and against it. The
# mean colour of the plant's pixels (linear) is green-dominant, and its hue stands within
# LEAF_HUE_TOLERANCE_DEG of the hue of the member's leaf cells' mean_rgb (by coverage and area).
# With every specular term removed the ten views (five members, two sides) stood 4 to 13 degrees
# off (the sun's warm tint and the sky's cool one); the tolerance is twice the worst of them, and
# the defect's views against the sun stood 27 to 69 off. A blue-grey pixel is blue at least green
# and not a fruit's red (red over 1.5 times both). Without any specular term a view already holds
# some (the sky's light on near-black leaves and grey bark against the sun: up to 0.096 of the
# leaning apple tree's pixels), so the view is drawn again with the material's `specular` at
# zero, and the specular terms may add at most SPECULAR_BLUE_GREY_MAX of the pixels to that share;
# the defect added 0.22 to 0.52 on every view, the fix 0.003 to 0.078.
const GARDEN_HOUR := 11.0
const LEAF_HUE_TOLERANCE_DEG := 25.0
const SPECULAR_BLUE_GREY_MAX := 0.10
# Round V41b: where a tree member's far tier must draw (and its 2 px distance less FAR_EDGE_M),
# and past which share of its 2 px distance it must draw nothing.
const FAR_SHOTS_M := [430.0, 800.0]
const FAR_EDGE_M := 10.0
const FAR_PAST := 1.1
# The census street (the cost table of docs/terrain.md): yards, patches, and the distances.
const CENSUS_YARDS := 40
const CENSUS_PATCHES := 7
const CENSUS_DISTANCES_M := [30.0, 100.0, 300.0, 600.0, 1200.0]
const CENSUS_TREE := "omenapuu_vanha"
const CENSUS_SHRUB := "punaherukka"
# The packed placement's fixed-look flag (vegetation::edits::FIXED_LOOK): the plant keeps its
# stored yaw and scale, as a garden plant does.
const FIXED_LOOK := 1 << 7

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
			_expect(meshes.all(func(mesh: Mesh) -> bool: return mesh.get_surface_count() == 0),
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
		# Round V41b: a tree's middle mesh holds its two last tiers (a shrub's is its merged mesh)
		# and its far tier the last one again (a shrub has none).
		var tree := String(member.kind) == "tree"
		var middle := [0, 0]
		for n in range(tiers.size()):
			var scene: Node = (load(FIXTURE_DIR + String(tiers[n].file)) as PackedScene).instantiate()
			var source: Mesh = (scene.find_children("*", "MeshInstance3D", true, false)[0] as MeshInstance3D).mesh
			scene.free()
			for surface in range(source.get_surface_count()):
				var slot := 1 if source.surface_get_material(surface).resource_name.ends_with("_cutout") else 0
				sums[slot] += _vertices(source, surface)
				if n == tiers.size() - 1:
					last[slot] += _vertices(source, surface)
				if n >= tiers.size() - 2:
					middle[slot] += _vertices(source, surface)
		var meshes := Species.garden_meshes(FIXTURE_DIR, index)
		for which in range(4):
			var mesh: ArrayMesh = meshes[which]
			var expected: Array = [sums, last, middle if tree else sums, last][which]
			if which == 3 and not Species.garden_has_far_tier(member):
				_expect(mesh.get_surface_count() == 0, "%s: no far tier" % member.name)
				continue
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
		print("garden_plant %s: merged %s vertices, far %s, middle %s, switches %s, reach %.1f m, middle from %.1f m, range %.1f m, far tier %s"
			% [member.name, sums, last, middle if tree else sums, switches,
				Species.garden_near_reach_m(member), Species.garden_middle_m(member),
				Species.garden_range_m(member), Species.garden_far_m(member)])

## Wind held at one phase, as vegetation_wind_gate_test: `wind_speed` zero leaves the offset a
## fixed function of position.
func _set_wind(strength: float) -> void:
	for material in Species._garden_material_list:
		material.set_shader_parameter("wind_strength", strength)
		material.set_shader_parameter("wind_speed", 0.0)

func _show(mesh: Mesh) -> void:
	_show_all([mesh])

## One plant at `_origin` per mesh of `meshes`, each its own MultiMesh (a near batch and a far
## tier drawing the same plant).
func _show_all(meshes: Array) -> void:
	for child in _holder.get_children():
		child.free()
	for mesh: Mesh in meshes:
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

## Round V41b, a real tree member's far tier (the coarse batch's mesh): drawn whole at FAR_SHOTS_M
## (the last tier's pixels, against that tier drawn by itself), drawn at its 2 px distance less
## FAR_EDGE_M (inside its dissolve out) and nothing at FAR_PAST times it; in the handover band the
## near batch's far mesh and the far tier together draw what the last tier drawn whole draws, each
## drawing part; in the middle band the middle mesh draws what the merged one does.
func _check_far_tier(index: int) -> void:
	_origin = Vector3.ZERO
	_set_wind(0.0)
	var member: Dictionary = Species.garden_info(Species.GARDEN_MODEL_DIR).members[index]
	var meshes := Species.garden_meshes(Species.GARDEN_MODEL_DIR, index)
	var last := Species.garden_switches_m(member).size() - 1
	var far := Species.garden_far_m(member)
	var whole := _tier_alone(meshes[1], last)
	var tier := _tier_alone(meshes[3], last + 1)
	var sizes := []
	for which in [2, 3]:
		var vertices := 0
		var triangles := 0
		for surface in range(meshes[which].get_surface_count()):
			vertices += _vertices(meshes[which], surface)
			triangles += meshes[which].surface_get_arrays(surface)[Mesh.ARRAY_INDEX].size() / 3
		sizes.append_array([vertices, triangles])
	print("garden_plant %s: middle mesh %d vertices, %d triangles; far tier %d vertices, %d triangles"
		% [member.name, sizes[0], sizes[1], sizes[2], sizes[3]])
	for distance_m: float in FAR_SHOTS_M + [far.y - FAR_EDGE_M]:
		_place(distance_m)
		_show(meshes[3])
		var drawn: PackedFloat32Array = (await _frame())[1]
		_show(tier)
		var alone: PackedFloat32Array = (await _frame())[1]
		var got := _differ(drawn, alone)
		print("garden_plant %s far tier at %.1f m: %d plant pixels, %.4f differ from the tier drawn whole"
			% [member.name, distance_m, got[1], got[0]])
		_expect(got[1] > 0, "%s: the far tier must draw at %.1f m" % [member.name, distance_m])
		if distance_m in FAR_SHOTS_M:
			_expect(got[0] <= TIER_DIFF_MAX, "%s: the far tier at %.1f m must draw the last tier whole: %s"
				% [member.name, distance_m, got])
	var beyond := far.y * FAR_PAST
	_place(beyond)
	_show(meshes[3])
	var past: PackedFloat32Array = (await _frame())[1]
	var left: int = _differ(past, past)[1]
	print("garden_plant %s: far tier to %.1f m, %d pixels at %.1f m" % [member.name, far.y, left, beyond])
	_expect(left == 0, "%s: the far tier must draw nothing at %.1f m" % [member.name, beyond])
	# The handover: the last tier dissolves out over [far.x, GARDEN_FADE far.x] as the far tier
	# dissolves in on the same thresholds, so together they draw each pixel once.
	var band := far.x * sqrt(Species.GARDEN_FADE)
	_place(band)
	_show(whole)
	var reference: PackedFloat32Array = (await _frame())[1]
	_show_all([meshes[1], meshes[3]])
	var both: PackedFloat32Array = (await _frame())[1]
	_show(meshes[1])
	var fine: int = _differ((await _frame())[1], reference)[1]
	_show(meshes[3])
	var coarse: int = _differ((await _frame())[1], reference)[1]
	var handover := _differ(both, reference)
	print("garden_plant %s handover at %.1f m: %d plant pixels, %.4f differ from the last tier whole (fine %d, coarse %d)"
		% [member.name, band, handover[1], handover[0], fine, coarse])
	_expect(handover[1] > 0 and handover[0] <= TIER_DIFF_MAX and fine > 0 and coarse > 0,
		"%s: in the handover band the fine and coarse batches together must draw the last tier once: %s, fine %d, coarse %d"
		% [member.name, handover, fine, coarse])
	# The middle mesh: from the end of the dissolve into the second to last tier to the reach.
	var middle_m := sqrt(Species.garden_middle_m(member) * Species.garden_near_reach_m(member))
	_place(middle_m)
	_show(meshes[0])
	var merged: PackedFloat32Array = (await _frame())[1]
	_show(meshes[2])
	var middle: PackedFloat32Array = (await _frame())[1]
	var moved := _moved(merged, middle)
	print("garden_plant %s middle mesh at %.1f m: %.4f of the plant's pixels differ from the merged mesh"
		% [member.name, middle_m, moved])
	_expect(_differ(merged, merged)[1] > 0 and moved == 0.0,
		"%s: the middle mesh at %.1f m must draw what the merged one does" % [member.name, middle_m])

## Round V41b, the cost table's garden street (docs/terrain.md): CENSUS_YARDS yards of one
## CENSUS_TREE and two CENSUS_SHRUB plants, over CENSUS_PATCHES patches, every plant at the
## stated distance. The products are the game's (SimulationNode.build_vegetation_product with the
## game's settings and catalogue, fixed-look garden pins); the patch's mesh choice is the stream
## layer's rule (merged, middle from garden_middle_m, far mesh from the reach; the far tier's own
## mesh); visibility ranges and shared bounds as the layer sets them. Draws and submitted
## triangles are the engine's counters (less an empty frame's), instances and drawn triangles
## (the tiers the shader keeps at that distance) are computed; the two counters must equal the
## computed draws and submitted triangles.
func _census() -> void:
	_origin = Vector3.ZERO
	_set_wind(0.0)
	var vegetation = Vegetation.new()
	vegetation.meshes = Species.build_meshes()
	var settings: PackedFloat64Array = vegetation._product_settings()
	var catalogue: PackedFloat32Array = vegetation._product_catalogue()
	vegetation.free()
	var members: Array = Species.garden_info(Species.GARDEN_MODEL_DIR).members
	var names := members.map(func(m: Dictionary) -> String: return String(m.name))
	var plants := {names.find(CENSUS_TREE): 1, names.find(CENSUS_SHRUB): 2}
	for distance_m: float in CENSUS_DISTANCES_M:
		for child in _holder.get_children():
			child.free()
		_place(distance_m)
		await _frame()
		var empty := _render_counts()
		var computed := {"draws": 0, "instances": 0, "submitted": 0, "drawn": 0}
		for patch in range(CENSUS_PATCHES):
			var yards := CENSUS_YARDS / CENSUS_PATCHES + int(patch < CENSUS_YARDS % CENSUS_PATCHES)
			var placements := PackedFloat32Array()
			for index: int in plants:
				var pin := ((Species.GARDEN_FIRST_VARIANT + index + 1) | FIXED_LOOK) << Vegetation.SPECIES_BITS
				for plant in range(yards * int(plants[index])):
					placements.append_array([0.0, 0.0, 0.0, 0.0, 1.0, float(pin | Species.BUSH)])
			# The fine tier's products are near-band within it; past it the coarse product draws.
			var product: Dictionary = SimulationNode.build_vegetation_product(placements, {},
				PackedFloat32Array(), Vector2.ZERO, distance_m <= Species.GARDEN_RANGE_M, false, settings, catalogue)
			_census_batches(product, distance_m, computed)
		var counts := await _census_frame()
		var draws: int = counts[0] - empty[0]
		var submitted: int = counts[1] - empty[1]
		print("garden_plant census at %.0f m: %d draws (engine), %d instances (computed), %d submitted triangles (engine), %d drawn triangles (computed); computed draws %d, submitted %d"
			% [distance_m, draws, computed.instances, submitted, computed.drawn, computed.draws, computed.submitted])
		_expect(draws == computed.draws and submitted == computed.submitted,
			"census at %.0f m: the engine's draws %d and triangles %d must be the computed %d and %d"
			% [distance_m, draws, submitted, computed.draws, computed.submitted])
	for child in _holder.get_children():
		child.free()

## Installs one census product's garden batches as the stream layer would, adding to `computed`
## what each visible batch costs at `distance_m`.
func _census_batches(product: Dictionary, distance_m: float, computed: Dictionary) -> void:
	var batches: PackedInt32Array = product.batches
	var bounds: PackedFloat32Array = product.bounds
	for at in range(0, batches.size(), 8):
		var batch := at / 8
		var index: int = batches[at + 2] - Species.GARDEN_FIRST_VARIANT
		if batches[at] != Species.BUSH or index < 0:
			continue
		var member: Dictionary = Species.garden_info(Species.GARDEN_MODEL_DIR).members[index]
		var meshes := Species.garden_meshes(Species.GARDEN_MODEL_DIR, index)
		var mesh: ArrayMesh = meshes[3]
		if batches[at + 1] != 4:
			var middle := Species.garden_middle_m(member)
			if distance_m >= Species.garden_near_reach_m(member):
				mesh = meshes[1]
			elif middle > 0.0 and distance_m >= middle:
				mesh = meshes[2]
			else:
				mesh = meshes[0]
		var lanes := bounds.slice(batch * 14, batch * 14 + 14)
		var multimesh := MultiMesh.new()
		multimesh.transform_format = MultiMesh.TRANSFORM_3D
		multimesh.use_colors = batches[at + 5] != 0
		multimesh.use_custom_data = batches[at + 6] != 0
		multimesh.mesh = mesh
		multimesh.instance_count = batches[at + 4]
		multimesh.buffer = product.buffers[batches[at + 7]]
		multimesh.custom_aabb = AABB(Vector3(lanes[0], lanes[1], lanes[2]), Vector3(lanes[3], lanes[4], lanes[5]))
		var node := MultiMeshInstance3D.new()
		node.multimesh = multimesh
		node.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		node.custom_aabb = AABB(Vector3(lanes[6], lanes[7], lanes[8]), Vector3(lanes[9], lanes[10], lanes[11]))
		node.visibility_range_begin = lanes[12]
		node.visibility_range_end = lanes[13]
		_holder.add_child(node)
		# The layer's ranges are from the shared bounds' centre, the plants' origin here.
		var centre := node.custom_aabb.get_center()
		var seen := _camera.position.distance_to(centre)
		if seen < lanes[12] or (lanes[13] > 0.0 and seen >= lanes[13]) or mesh.get_surface_count() == 0:
			continue
		var count: int = batches[at + 4]
		computed.draws += mesh.get_surface_count()
		computed.instances += count
		for surface in range(mesh.get_surface_count()):
			var arrays := mesh.surface_get_arrays(surface)
			var indices: PackedInt32Array = arrays[Mesh.ARRAY_INDEX]
			var custom: PackedFloat32Array = arrays[Mesh.ARRAY_CUSTOM0]
			computed.submitted += indices.size() / 3 * count
			for triangle in range(0, indices.size(), 3):
				var vertex: int = indices[triangle] * 4
				# garden_plant.gdshaderinc keeps a tier from its begin to GARDEN_FADE times its end.
				var begin := custom[vertex + 1]
				if distance_m < custom[vertex + 2] * Species.GARDEN_FADE and (begin <= 0.0 or distance_m > begin):
					computed.drawn += count

## The engine's draw calls and primitives of the visible pass this frame.
func _render_counts() -> Array:
	return [_viewport.get_render_info(Viewport.RENDER_INFO_TYPE_VISIBLE, Viewport.RENDER_INFO_DRAW_CALLS_IN_FRAME),
		_viewport.get_render_info(Viewport.RENDER_INFO_TYPE_VISIBLE, Viewport.RENDER_INFO_PRIMITIVES_IN_FRAME)]

func _census_frame() -> Array:
	await _frame()
	return _render_counts()

## The hue in degrees of the coverage- and area-weighted mean of a member's leaf cells' mean_rgb.
func _leaf_hue_deg(member: Dictionary) -> float:
	var sum := Vector3.ZERO
	for cell: Dictionary in member.cells:
		if cell.role == "leaf":
			var weight := float(cell.coverage) * float(cell.rect_px[2]) * float(cell.rect_px[3])
			sum += Vector3(cell.mean_rgb[0], cell.mean_rgb[1], cell.mean_rgb[2]) * weight
	return Color(sum.x, sum.y, sum.z).h * 360.0

## The game's daylight at GARDEN_HOUR (DayCycle's palette, as scene_lighting.gd applies it): the
## sun's colour, energy, direction and shadow, the ambient colour and energy, and the game's hemisphere sky
## for reflections behind the magenta background, with no cloud deck. Returns the sun's direction.
func _game_daylight(environment: Environment, light: DirectionalLight3D) -> Vector3:
	var sample := DayCycle.create_sample()
	DayCycle.sample_into(GARDEN_HOUR / 24.0, sample)
	light.light_color = sample.key_color
	light.light_energy = sample.key_energy
	light.shadow_enabled = true
	light.global_transform = Transform3D(Basis.looking_at(-sample.key_direction, Vector3.UP), Vector3.ZERO)
	environment.ambient_light_source = Environment.AMBIENT_SOURCE_COLOR
	environment.ambient_light_color = sample.ambient_color
	environment.ambient_light_energy = sample.ambient_energy
	var material := ShaderMaterial.new()
	material.shader = SceneLighting.SKY_CLOUD_SHADER
	material.set_shader_parameter("hemisphere_curve", SceneLighting.SKY_HEMISPHERE_CURVE)
	material.set_shader_parameter("sun_curve", SceneLighting.SKY_SUN_CURVE)
	material.set_shader_parameter("cloud_cover", 0.0)
	for name in ["sky_zenith", "sky_horizon", "sky_nadir", "sun_disk_color"]:
		material.set_shader_parameter(name + "_color" if name.begins_with("sky") else name, sample.get(name))
	for name in ["sun_disk_direction", "sun_disk_intensity", "sun_disk_deg", "sun_halo_deg", "sun_halo_strength"]:
		material.set_shader_parameter(name, sample.get(name))
	var sky := Sky.new()
	sky.sky_material = material
	environment.sky = sky
	environment.reflected_light_source = Environment.REFLECTION_SOURCE_SKY
	RenderingServer.global_shader_parameter_set("weather_clouds", Vector4.ZERO)
	return sample.key_direction

## Each real member at the middle of its LOD0 band in the game's daylight, the camera on the sun's
## side (`side` 1) or opposite it (-1): its colour (see LEAF_HUE_TOLERANCE_DEG).
func _check_colour(index: int, sun: Vector3, side: float) -> void:
	_origin = Vector3.ZERO
	_set_wind(0.0)
	var member: Dictionary = Species.garden_info(Species.GARDEN_MODEL_DIR).members[index]
	var switches := Species.garden_switches_m(member)
	_show(Species.garden_meshes(Species.GARDEN_MODEL_DIR, index)[0])
	var height := float(member.height_m)
	var distance_m := sqrt(NEAREST_SHOT_M * switches[0].y)
	var toward := Vector3(sun.x, 0.0, sun.z).normalized() * side
	_camera.position = toward * distance_m + Vector3(0.0, height * 0.6, 0.0)
	_camera.fov = 2.0 * rad_to_deg(atan(height * 0.7 / distance_m))
	_camera.look_at(Vector3(0.0, height * 0.55, 0.0), Vector3.UP)
	var lit: Array = await _colour()
	var materials := _materials(Species.garden_meshes(Species.GARDEN_MODEL_DIR, index)[0])
	for material in materials:
		material.set_shader_parameter("specular", 0.0)
	var matte: Array = await _colour()
	for material in materials:
		material.set_shader_parameter("specular", 0.5)
	var mean: Vector3 = lit[0]
	var plant: int = lit[2]
	var hue := Color(mean.x, mean.y, mean.z).h * 360.0
	var leaf := _leaf_hue_deg(member)
	var off := absf(fposmod(hue - leaf + 180.0, 360.0) - 180.0)
	var added: float = lit[1] - matte[1]
	print("garden_plant %s colour at LOD0, %s: mean linear (%.4f, %.4f, %.4f), hue %.1f against the leaves' %.1f (%.1f off), blue-grey %.4f of %d pixels, %.4f with no specular (added %.4f)"
		% [member.name, "sunlit side" if side > 0.0 else "shaded side", mean.x, mean.y, mean.z, hue, leaf, off,
			lit[1], plant, matte[1], added])
	_expect(plant > 0 and mean.y > mean.x and mean.y > mean.z, "%s must draw green leaves: %s" % [member.name, mean])
	_expect(off <= LEAF_HUE_TOLERANCE_DEG, "%s: hue %.1f must stand within %.0f degrees of the leaves' %.1f"
		% [member.name, hue, LEAF_HUE_TOLERANCE_DEG, leaf])
	_expect(added <= SPECULAR_BLUE_GREY_MAX, "%s: the specular terms turn %.4f of the pixels blue-grey, at most %.2f"
		% [member.name, added, SPECULAR_BLUE_GREY_MAX])

## The garden shader materials a member's mesh draws with (its family's, shared by its members).
func _materials(mesh: Mesh) -> Array[ShaderMaterial]:
	var materials: Array[ShaderMaterial] = []
	for surface in range(mesh.get_surface_count()):
		materials.append(mesh.surface_get_material(surface) as ShaderMaterial)
	return materials

## The frame's plant pixels (all but the magenta background): their mean colour (linear), the
## share that is blue-grey and their count.
func _colour() -> Array:
	await process_frame
	await process_frame
	await RenderingServer.frame_post_draw
	var image := _viewport.get_texture().get_image()
	var sum := Vector3.ZERO
	var plant := 0
	var blue_grey := 0
	for y in range(image.get_height()):
		for x in range(image.get_width()):
			var c := image.get_pixel(x, y)
			if c.r > 0.5 and c.b > 0.5 and c.g < 0.3:
				continue
			plant += 1
			var linear := c.srgb_to_linear()
			sum += Vector3(linear.r, linear.g, linear.b)
			blue_grey += int(c.b >= c.g and not c.r > 1.5 * maxf(c.g, c.b))
	return [sum / maxf(float(plant), 1.0), float(blue_grey) / maxf(float(plant), 1.0), plant]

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
			if Species.garden_has_far_tier(members[index]):
				await _check_far_tier(index)
	await _census()
	var sun := _game_daylight(environment, light)
	for index in range(members.size()):
		if not members[index].get("reserved", false):
			for side in [1.0, -1.0]:
				await _check_colour(index, sun, side)
	_viewport.queue_free()
	await process_frame
	print("Garden plant tests: %d failures" % _failures)
	quit(0 if _failures == 0 else 1)
