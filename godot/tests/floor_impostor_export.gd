# SPDX-License-Identifier: GPL-3.0-or-later

## Exports the forest floor's reduced models, as the game builds them, with the layouts of its
## patches (understory_floor.gd patch_layouts) and of each set's first tile whole, for the ground
## under it, for the vegetation repository's floor impostor bake (tools/bake_floor_impostors.py
## there), which places each layout's plants from the models. Arguments: the JSON
## file to write and, optionally, one for the group layouts (group_layouts). Runs with Godot's headless dummy renderer; no gameplay scene.
extends SceneTree

const Species = preload("res://scripts/renderers/tree_species.gd")
const Floor = preload("res://scripts/renderers/understory_floor.gd")
const Measure = preload("res://tests/vegetation_lod_measure.gd")
const VegetationPack := preload("res://scripts/renderers/vegetation_pack.gd")

func _initialize() -> void:
	if not VegetationPack.available():
		printerr("FAIL %s: set METRUM_VEGETATION_PACK to a pack folder" % VegetationPack.refusal())
		quit(1)
		return
	var args := OS.get_cmdline_user_args()
	if args.is_empty() or args.size() > 2:
		quit(2)
		return
	var file := FileAccess.open(args[0], FileAccess.WRITE)
	if file == null:
		quit(3)
		return
	file.store_string(source_json())
	if args.size() == 2:
		var groups := FileAccess.open(args[1], FileAccess.WRITE)
		if groups == null:
			quit(3)
			return
		groups.store_string(groups_json())
	quit()

## The layouts of the floor's groups (VEG-56), placed from source_json's meshes. Kept apart, so a
## pack without groups keeps its source digest; the groups' digest is of both texts.
static func groups_json() -> String:
	return JSON.stringify(Floor.group_layouts(), "", true, true)

## Every impostor model's reduced mesh in layer order, the rocks' and logs' that the grounds
## place, and the patch and ground layouts: the bake places each layout's plants from these
## meshes. Its exact bytes are the bake's source digest, so the game can tell a stale floor bake.
static func source_json() -> String:
	var models := []
	for name in Floor.impostor_models():
		var data := reduced(name)
		data["model"] = name
		models.append(data)
	var grounds := ground_layouts()
	var solids := {}
	for layout: Dictionary in grounds:
		for p: Dictionary in layout["placements"]:
			if Floor.SHADOW_FORMS.has(String(p["name"]).get_slice("_", 0)):
				solids[p["name"]] = true
	var solid_meshes := []
	var names: Array = solids.keys()
	names.sort()
	for name: String in names:
		var data := reduced(name)
		data["model"] = name
		solid_meshes.append(data)
	return JSON.stringify({"models": models, "solids": solid_meshes,
		"patches": Floor.patch_layouts(), "grounds": grounds}, "", true, true)

## The model's reduced mesh as export_mesh writes it.
static func reduced(name: String) -> Dictionary:
	var data := Measure.export_mesh(floor_mesh(name + "_lod1"), -1, 0, 1)
	# The opaque floor material's atlas is generated with mipmaps at run time and has no file of
	# its own: name the pack file it came from.
	for surface: Dictionary in data.surfaces:
		if surface.get("parameters", {}).has("texture_albedo"):
			surface.shader = "floor_opaque"
			surface.parameters = {"texture_albedo": "pack://understory/understory_albedo.png"}
	return data

## Each set's first tile with every plant, rocks and logs too, as the ground seen from above:
## {"name": "ground_<set>", "set", "placements"}. A plant within GROUND_WRAP_M of an edge comes
## again from the opposite side, so the top-down bake of the tile's square repeats seamlessly.
const GROUND_WRAP_M := 1.5

static func ground_layouts() -> Array:
	var layouts := []
	for set_name in Floor.SET_NAMES:
		var data = Floor.VegetationPack.json(Floor.TILE_DIR + set_name + ".json")
		if data == null:
			continue
		var placements := []
		for p: Dictionary in (data["tiles"][0] as Dictionary)["placements"]:
			var xz := Vector2(float(p["x"]), -float(p["y"]))
			for dz in [-1, 0, 1]:
				for dx in [-1, 0, 1]:
					var at := xz + Vector2(dx, dz) * 12.0
					if absf(at.x) > 6.0 + GROUND_WRAP_M or absf(at.y) > 6.0 + GROUND_WRAP_M:
						continue
					placements.append({"name": p["name"], "x": at.x, "z": at.y,
						"yaw": float(p["yaw"]), "size": float(p["size"])})
		layouts.append({"name": "ground_" + set_name, "set": set_name, "placements": placements})
	return layouts

## The floor model as understory_floor.gd builds it, without its floor's fade bands.
static func floor_mesh(name: String) -> ArrayMesh:
	if Floor.CARD_FORMS.has(name.get_slice("_", 0)):
		return Species._authored_mesh(Species.UNDERSTORY_MODEL_DIR, "understory.json", name,
			Species.SHRUB_SWAY_PER_M)
	return Species._understory_opaque(name)
