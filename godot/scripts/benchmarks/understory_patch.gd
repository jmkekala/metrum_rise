# SPDX-License-Identifier: GPL-3.0-or-later

## Debug only: the modelled 12 m forest-floor study patch (tools/model_understory.py, its
## scatter() and ground_props() placements exported from Blender as JSON) placed on the terrain,
## drawn with the game's own understory meshes and materials (tree_species.gd), over the dark duff
## floor of the study render. It tests how the authored patch survives the game's renderer before
## any placement rule is built on it. Blender's ground plane is XY with Z up; Godot's is XZ with
## Y up, so a Blender (x, y) lands at (x, -y) and a yaw about Z is the same yaw about Y.
extends Node3D

const TreeSpecies := preload("res://scripts/renderers/tree_species.gd")
const CARD_FORMS := ["bilberry", "fern", "lingonberry", "heather", "crowberry", "bogberry",
	"labrador", "gale", "willow"]
# The study render's duff ramp, linear, mottled per vertex (Blender noise ramp .35 to .65).
const FLOOR_DARK := Color(0.026, 0.012, 0.006)
const FLOOR_LIGHT := Color(0.123, 0.067, 0.031)
const FLOOR_STEPS := 96

var origin := Vector2.ZERO
var counts := {}

static func create(json_path: String, at: Vector2, sim: Node, reduced: bool) -> Node3D:
	var patch: Node3D = load("res://scripts/benchmarks/understory_patch.gd").new()
	patch.origin = at
	patch._build(JSON.parse_string(FileAccess.get_file_as_string(json_path)), sim, reduced)
	return patch

func _build(data: Dictionary, sim: Node, reduced: bool) -> void:
	var by_model := {}
	for p: Dictionary in data["placements"]:
		by_model.get_or_add(p["name"], []).append(p)
	for model: String in by_model:
		var name := model + ("_lod1" if reduced else "")
		var mesh: ArrayMesh
		if CARD_FORMS.has(model.get_slice("_", 0)):
			mesh = TreeSpecies._authored_mesh(TreeSpecies.UNDERSTORY_MODEL_DIR, "understory.json",
				name, TreeSpecies.SHRUB_SWAY_PER_M)
		else:
			mesh = TreeSpecies._understory_opaque(name)
		var mm := MultiMesh.new()
		mm.transform_format = MultiMesh.TRANSFORM_3D
		mm.use_colors = true
		mm.mesh = mesh
		var list: Array = by_model[model]
		mm.instance_count = list.size()
		for i in list.size():
			var p: Dictionary = list[i]
			var xz := origin + Vector2(float(p["x"]), -float(p["y"]))
			var basis := Basis(Vector3.UP, float(p["yaw"])).scaled(Vector3.ONE * float(p["size"]))
			mm.set_instance_transform(i, Transform3D(basis,
				Vector3(xz.x, float(sim.get_world_surface_height(xz)), xz.y)))
			mm.set_instance_color(i, Color.WHITE)
		var draw := MultiMeshInstance3D.new()
		draw.multimesh = mm
		add_child(draw)
		counts[model] = list.size()
	_add_floor(sim)

# The study render's duff: a 12 m sheet on the ground, a centimetre up.
func _add_floor(sim: Node) -> void:
	var surface := SurfaceTool.new()
	surface.begin(Mesh.PRIMITIVE_TRIANGLES)
	var step := 12.0 / FLOOR_STEPS
	var heights := {}
	for j in FLOOR_STEPS + 1:
		for i in FLOOR_STEPS + 1:
			var xz := origin + Vector2(-6.0 + i * step, -6.0 + j * step)
			heights[Vector2i(i, j)] = Vector3(xz.x, float(sim.get_world_surface_height(xz)) + 0.01, xz.y)
	for j in FLOOR_STEPS:
		for i in FLOOR_STEPS:
			var a: Vector3 = heights[Vector2i(i, j)]
			var b: Vector3 = heights[Vector2i(i + 1, j)]
			var c: Vector3 = heights[Vector2i(i, j + 1)]
			var d: Vector3 = heights[Vector2i(i + 1, j + 1)]
			for v in [a, c, b, b, c, d]:
				surface.set_normal(Vector3.UP)
				surface.set_color(_duff(v))
				surface.add_vertex(v)
	var material := StandardMaterial3D.new()
	material.cull_mode = BaseMaterial3D.CULL_DISABLED
	material.vertex_color_use_as_albedo = true
	material.roughness = 1.0
	# The game's ambient comes from its own shaders, not the environment: a plain material
	# stands black in shade. The understory's opaque forms take the same route.
	surface.set_material(TreeSpecies.WindowMaterials.create(material))
	var floor := MeshInstance3D.new()
	floor.mesh = surface.commit()
	add_child(floor)

func _duff(v: Vector3) -> Color:
	var noise := 0.5 + 0.5 * sin(v.x * 7.1 + sin(v.z * 5.3) * 2.0) * cos(v.z * 6.7 + sin(v.x * 4.1) * 2.0)
	noise = clampf((noise - 0.2) / 0.6, 0.0, 1.0)
	# The duff shows only between the plants, in their shade: darker and greyer than the lit ramp.
	var duff := FLOOR_DARK.lerp(FLOOR_LIGHT, noise)
	var grey := (duff.r + duff.g + duff.b) / 3.0
	return Color(lerpf(duff.r, grey, 0.35), lerpf(duff.g, grey, 0.35), lerpf(duff.b, grey, 0.35)) * 0.6

## A Blender-frame point of the study cameras (patch-relative, Z up) in the world.
func world_point(sim: Node, blender: Vector3) -> Vector3:
	var ground := float(sim.get_world_surface_height(origin))
	return Vector3(origin.x + blender.x, ground + blender.z, origin.y - blender.y)
