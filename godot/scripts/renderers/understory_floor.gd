# SPDX-License-Identifier: GPL-3.0-or-later

## The forest floor's pack: seamless 12 m tiles of 3D ground cover (tools/understory_tiles.py, one
## file per floor set in the vegetation pack's understory/tiles), their models, their baked pictures
## and their materials.
##
## This script loads them and hands them to the streaming node (_catalogue, `StreamNode.attach_floor`),
## whose Rust chooses the chunks around the camera, lays them out in the background and draws them
## (sim/render/stream/layers/floor.rs; what grows where is in vegetation_api/floor_layout/rules.rs). It
## keeps the resources alive, and no node is made a chunk. The floor streams while this node processes
## and draws while it is visible.
##
## Levels: each plant draws its full model out to its own switch distance (_switch_m: SMALL_SWITCH_M
## for the low cover, LARGE_SWITCH_M for rocks and logs) and its reduced model beyond, handing over
## plant by plant over SWITCH_BAND_M (floor_fade.gdshaderinc). Past IMPOSTOR_SWITCH_M, or
## for COVER_FORMS where the patches begin to come in, a plant with a baked impostor
## (impostor_models; the vegetation pack's impostors/floor_impostors.json) draws that instead, one
## quad, handing over the same way. Past GraphicsLevels.FLOOR_PLANTS_M the plants give way to patches
## (patch_layouts): PATCH_M squares cut from the tiles, each baked as one impostor
## (impostors/floor_patches.json), scattered PATCH_STEP_M apart at any turn and overlapping by
## their ragged edges (floor_impostor.gdshaderinc) out to GraphicsLevels.FLOOR_END_M, where they
## dissolve by their distance from the camera into the ground the terrain draws (understory_ground). Rocks and logs keep their reduced model to REDUCED_M, and the duff
## thins out over FLOOR_FADE_M. Without a patch bake the plants' impostors last to FLOOR_FADE_M.
## No patch carries the water's plants: the far chunks lay their impostors over the field's beds
## instead, and past them the water takes the beds' colour
## (water_plant_tint.gd).
extends Node3D

const TerrainBiomeDebug := preload("res://scripts/renderers/terrain_biome_debug.gd")

const TreeSpecies := preload("res://scripts/renderers/tree_species.gd")
const GraphicsLevels := preload("res://scripts/core/graphics_levels.gd")
const VegetationPack := preload("res://scripts/renderers/vegetation_pack.gd")
const PipelineTemplate := preload("res://scripts/renderers/pipeline_template.gd")
const IMPOSTOR_SHADER := preload("res://scripts/shaders/floor_impostor.gdshader")
const PATCH_SHADER := preload("res://scripts/shaders/floor_patch_impostor.gdshader")
# Relative to the vegetation pack's vegetation/ folder.
const TILE_DIR := "understory/tiles/"
const CARD_FORMS := ["bilberry", "fern", "lingonberry", "heather", "crowberry", "bogberry",
	"labrador", "gale", "willow"]
# Opaque forms large enough to be worth a shadow, in the full ring only.
const SHADOW_FORMS := ["bedrock", "rock", "log"]
# The lake's standing plants, whose full models also cast: a bed without its own shade reads flat.
# building_windows.gdshader WATER_PLANT_TRANSMISSION.
const WATER_TRANSMISSION := 3.0
const WATER_SHADOW_FORMS := ["reed", "clubrush", "fensedge"]
# Forms that lie along the ground and tilt with its slope. A slab set level on a hillside sank
# its uphill half and lifted its downhill edge, showing the dark skirt meant to stay buried; a
# low mat (lichen, moss, litter, duff) set level sank its uphill half the same way, leaving pale
# ovals over bare ground on every hillside. Sphagnum stays level for its pools.
const LIES_FLAT := ["bedrock", "log", "lichen", "moss", "drymoss", "litter", "duff"]
# The water's plants: each BED_STEP_M lattice point, moved a little by its hash,
# holds one reed, lily, club-rush or sedge plant or none, chosen from the field's densities
# and the stand noise. The near chunks, the far ones and the water's
# own colour past them (water.gdshader water_plant_bed) all read that one rule, so a bed keeps its
# plants, its gaps and its outline from the shore to the highest view. A floating form
# (SURFACE_FORMS) stands at the water's surface, the others on its bed, or half a metre under the
# surface where the drawn bed lies deeper: the field's beds follow a littoral bed, gentle in
# sheltered water, while the importer's uncharted bed drops 1.5 m within 10 m of the shore and
# would drown a bed 50 m out.
const WATER_FORMS := ["lily", "reed", "clubrush", "fensedge"]
const SURFACE_FORMS := ["lily"]
# The forms drawn as open-air blades: they pass the sun, keep their painted colour and take the
# sky's ambient. The bank's plants (shore_*) answer the light as the bed's beside them do, or a
# line showed at the water.
const OPEN_FORMS := ["shore", "lily", "reed", "clubrush", "fensedge"]
# The baked cover from which a water impostor's texel draws (floor_impostor.gdshaderinc alpha_cut).
const WATER_ALPHA_CUT := 0.16
const BED_STEP_M := 1.2
# Per kind of bed plant: none, a reed clump (1.6 m across), a lily's pads (1.2 m), a club-rush
# clump (1.4 m), a sedge tussock (1.4 m).
const BED_MODELS := [[], ["reed_0", "reed_1"], ["lily_0", "lily_1", "lily_2", "lily_3"],
	["clubrush_0", "clubrush_1"], ["fensedge_0", "fensedge_1"]]
# Forms that bend in the wind as the grass does (vegetation_wind.gdshaderinc floor_wind_bend), by
# their model name less its index: the lakeshore's upright plants. The heath's dwarf shrubs are
# stiff woody mats a hand high, which a grass's bend would move by under a centimetre; the
# forest floor's bilberry and fern sway already through their card material
# (TreeSpecies.SHRUB_SWAY_PER_M). Lilies float and move only under a helicopter (rotor_wind_float).
const SWAY_FORMS := ["shore_reed", "shore_sedge", "shore_meadowsweet", "shore_gale",
	"shore_willow", "shore_green", "shore_loosestrife", "reed", "clubrush", "fensedge"]
# Floor weights and the class-to-set mapping live in biome_api/floor.rs.
const SET_NAMES := ["mesic", "dry_heath", "rocky", "spruce_mire", "pine_mire", "herb_rich", "lakeshore"]
# Switch distances from full to reduced models, scaled by size as plant LOD is (a fern switches
# near, a boulder far): the hand-high cover at SMALL_SWITCH_M, rocks and logs at LARGE_SWITCH_M.
const SMALL_SWITCH_M := 12.0
const LARGE_SWITCH_M := 36.0
const SWITCH_BAND_M := 3.0
# Past this a plant with an impostor draws it instead of its reduced model: a leafy plant's
# impostor nearer is a flat blob. The litter's switches at
# LITTER_SWITCH_M: half the floor's reduced triangles, and specks that far off either way.
const IMPOSTOR_SWITCH_M := 36.0
const LITTER_SWITCH_M := 16.0
# The bank's plants switch nearer, as the strip holds many: to the reduced model, and its thin
# blades, whose impostor keeps their cover (STEM_M), to that.
const SHORE_SWITCH_M := 8.0
const SHORE_BLADE_SWITCH_M := 24.0
const SHORE_BLADES := ["shore_sedge", "shore_green", "shore_reed"]
const LITTER_FORMS := ["litter", "duff"]
# The plants that cover most of the forest floor. Seen at a slant their impostors are smooth pale blots that
# hide the litter between them, so their models reach on to the patches (_models_m).
const COVER_FORMS := ["bilberry", "moss"]
# The levels a plant may draw at (_levels). A water form's impostor is one of its own: no patch
# carries the water's plants (the patch bake lays a set's land plants), so a lily or reed keeps its
# impostor to the ring's end, with a material that fades at FLOOR_FADE_M instead of at the patch
# switch.
const FULL := 1
const REDUCED := 2
const CARD := 4
const WATER_CARD := 8
const IMPOSTOR_FILE := "impostors/floor_impostors.json"
# Past GraphicsLevels.floor_plants_m a plant gives way to its patch (rocks and logs excepted),
# handing over by distance over this last share of it.
const PATCH_BAND_SHARE := 0.2
# A patch: a PATCH_M square of a tile's plants. PATCHES_PER_SET squares of each set, at
# PATCH_SQUARES of the tile's 4 x 4 (row-major from the tile's -x, -z corner), from its tiles in
# turn: spread over the tiles so the patches differ.
const PATCH_M := 3.0
# Patches stand PATCH_STEP_M apart, each moved a little from its cell's centre
# and turned by any angle, so the rounded squares the shader keeps of them overlap without a
# lattice. On a PATCH_M grid at quarter turns the squares met edge to edge, and the six squares
# of a set repeated as a visible grid. A whole number of steps a far chunk.
const PATCH_STEP_M := 2.0
const PATCHES_PER_SET := 6
const PATCH_SQUARES := [5, 10, 3, 12, 6, 9]
# Groups (VEG-56): where the floor is the GROUP_SET alone, the patch level draws the tile's own
# plants instead of a scattered patch: each GROUP_M square of the tile stamped there, baked as one
# impostor and stood at the same place, turn and mirror, so the handover swaps a
# square's plants for a picture of the same plants. Decided per 6 m block, a whole number
# of group and patch cells; mixed blocks keep the patches.
const TILE_M := 12.0
const GROUP_M := 3.0
const GROUP_SET := "mesic"
const GROUP_FILE := "impostors/floor_groups.json"
const PATCH_FILE := "impostors/floor_patches.json"
# Chunk bands: a chunk whose nearest point lies beyond a switch draws no level that ends there. The
# patches' switch follows them (_bands_m).
const MODEL_BANDS_M: Array[float] = [SMALL_SWITCH_M, LITTER_SWITCH_M, LARGE_SWITCH_M]
# How far the chunks of single plants reach.
const REDUCED_M := 90.0
# The band over which the plants and the duff thin out by their distance from the camera, ending
# inside REDUCED_M, so the ring ends in a fray rather than the chunks' straight sides
# (floor_fade.gdshaderinc).
const FLOOR_FADE_M := Vector2(74.0, 88.0)
# Duff colours, linear, per set: near (mottled between dark and light) and far (the carpet's lit
# mean, which the reduced plants leave showing through).
const DUFF := {
	"mesic": [Color(0.022, 0.015, 0.004), Color(0.080, 0.058, 0.014), Color(0.05, 0.07, 0.025)],
	# Rock heath: pale grey-tan sand and litter between the lichen. The far colour is what the
	# patches draw (VEG-46, 2026-12-16): their baked albedo, 0.20 0.20 0.12 seen from 150 m, times
	# the sun their plants' normals take, 0.83 of a level ground's at noon, at any turn. The
	# tiles' own mean albedo, 0.38, is about twice that and drew the ground past them near white.
	# The pack's litter and lichen turned grey (VEG-51): the bake's ground mean went from 0.254
	# 0.257 0.146 to 0.246 0.255 0.180 and the far colour, 0.17 0.166 0.099, moved with it. The
	# near duff is grey litter and lichen crust, the rocky set's granite: the brown and tan
	# mottle, 0.14 0.12 0.08 to 0.34 0.3 0.21, drew bare brown soil between the lichen.
	"dry_heath": [Color(0.10, 0.10, 0.085), Color(0.30, 0.30, 0.27), Color(0.165, 0.165, 0.122)],
	# Rocky: the far colour matches the patches' rock seen from 120 m at noon (RENDER-89); the
	# dry heath's, which it had taken, drew the outcrop from afar cream, 1.4x as bright. Its
	# blue rose with the grey litter as the dry heath's did (VEG-51; 0.129 0.135 0.101 before).
	"rocky": [Color(0.13, 0.13, 0.125), Color(0.34, 0.34, 0.32), Color(0.125, 0.134, 0.122)],
	"spruce_mire": [Color(0.012, 0.008, 0.005), Color(0.05, 0.035, 0.02), Color(0.10, 0.15, 0.028)],
	"pine_mire": [Color(0.018, 0.012, 0.006), Color(0.075, 0.054, 0.02), Color(0.122, 0.168, 0.044)],
	"herb_rich": [Color(0.022, 0.012, 0.006), Color(0.103, 0.058, 0.023), Color(0.044, 0.073, 0.016)],
	# Lakeshore: the far colour is its plants seen from 120 m at noon on an open island (VEG-51),
	# and the terrain draws it unlifted under crowns too (terrain_surface.gdshaderinc); the
	# earlier one, 0.047 0.069 0.017, drew a shore-only island near-black from afar.
	# Near: moss and seedlings a little darker than the meadow's ground once _duff has greyed them,
	# so no brown band parts the strip from the meadow.
	"lakeshore": [Color(0.110, 0.190, 0.008), Color(0.185, 0.315, 0.012), Color(0.108, 0.140, 0.036)],
}
const FAR_BAND_M := Vector2(15.0, 45.0)
# What brings the plants' pictures and the patches to the colour of the near plants (VEG-46): the
# mean over spots of the same ground drawn each way, sunlit, at noon and at 21 h.
const PICTURE_GAIN := Vector3(1.31, 1.25, 1.30)
const PATCH_GAIN := {"mesic": Color(0.88, 0.88, 1.04)}

## Per set: Array of tiles, each a Dictionary of PackedArrays (model, x, z, yaw, size).
var _sets := {}
var _models: PackedStringArray = []
# Per mesh name, its height when it sways (SWAY_FORMS), else 0 (_sway_height).
var _sway_heights := {}
var _meshes := {}
# The node that streams and draws the floor, once it took the catalogue.
var _stream: Node
# Kept across the menu and world scenes so the duff retains its compiled pipelines.
static var _duff_surface: ShaderMaterial
## Impostor array layer per floor model; empty when the pack has no floor bake.
var _impostor_layers := {}
var _impostor_material: ShaderMaterial
var _water_impostor_material: ShaderMaterial
# The far chunks' water impostors: fading in over FLOOR_FADE_M.
var _far_water_material: ShaderMaterial
# BED_MODELS as model indices (_index_bed_models).
var _bed_models: Array[PackedInt32Array] = []
var _impostor_quad: QuadMesh
# The impostors' layer_data, whose hand-over bands follow the graphics level (_hand_over).
var _impostor_data: Image
var _impostor_rows: ImageTexture
## Patch array layers per floor set; empty when the pack has no patch bake.
var _patch_sets := {}
## The first group's array layer; -1 when the pack has no group bake.
var _group_first := -1
# A far chunk draws with a copy of it over its own cover (layers/floor/draws.rs).
var _patch_material: ShaderMaterial
var _patch_quad: QuadMesh
## The floor seen from above per set, for the terrain (global understory_ground).
var _ground: Texture2DArray
# What the grass was told last (thin_grass).
var _thinned_by: Texture2D
# Where the floor was last told to end, its single plants to give way to patches (z) and the sun's
# shadows to end (w).
var _laid_to_m := Vector4.ZERO
var _thinned_over := Vector4.ZERO
## Main-thread time of the models' and the catalogue's making, for the captures.
var mesh_warm_us := 0

## What the first close view draws of the floor (`RENDER-160`): its opaque plants, their cards, the
## patches and the duff, each on its real vertex format. No floor models or textures are loaded.
## O(1), at startup only.
static func pipeline_prewarm_surfaces() -> Array:
	var source := StandardMaterial3D.new()
	source.normal_enabled = true
	source.vertex_color_use_as_albedo = true
	var opaque := TreeSpecies.WindowMaterials.create(source, false,
		TreeSpecies.WindowMaterials.DEFAULT_BRIGHTNESS, Vector2.ZERO, false, true)
	var format := Mesh.ARRAY_FORMAT_NORMAL | Mesh.ARRAY_FORMAT_TANGENT | Mesh.ARRAY_FORMAT_COLOR \
		| Mesh.ARRAY_FORMAT_TEX_UV
	var quad := QuadMesh.new()
	return [[PipelineTemplate.format_mesh(format), opaque],
		[quad, PipelineTemplate.bare(IMPOSTOR_SHADER)], [quad, PipelineTemplate.bare(PATCH_SHADER)],
		[PipelineTemplate.format_mesh(format | Mesh.ARRAY_FORMAT_TEX_UV2), _duff_material()]]

func _ready() -> void:
	for set_name in SET_NAMES:
		var data = VegetationPack.json(TILE_DIR + set_name + ".json")
		if data == null:
			push_error("Understory floor: tile set %s did not load" % set_name)
			continue
		_sets[set_name] = _pack_tiles(data)
	_index_bed_models()
	_load_impostors()
	_load_patches()
	apply_graphics_settings()
	add_to_group("graphics_settings")
	# Menu pipeline templates do not import the floor GLBs or convert their
	# vertex colours. Prime both levels before the first streaming budget.
	var started := Time.get_ticks_usec()
	var sim := get_parent().get_node_or_null("SimulationNode")
	var stream := get_parent().get_node_or_null("StreamNode")
	if sim != null and stream != null and not _models.is_empty():
		if stream.attach_floor(self, sim, get_parent().get_node_or_null("Terrain"), _catalogue()):
			_stream = stream
		else:
			push_error("Understory floor: the pack's floor does not fit together")
	mesh_warm_us = Time.get_ticks_usec() - started

func _exit_tree() -> void:
	if is_instance_valid(_stream):
		_stream.detach_floor()

## Lays the floor as far as the player chose, under shadows that reach as far as chosen. Another reach
## streams it anew: a far chunk draws with a copy of the patches' material.
func apply_graphics_settings() -> void:
	RenderingServer.global_shader_parameter_set(&"floor_view_end_m", GraphicsLevels.floor_end_m())
	var end := GraphicsLevels.floor_end_m()
	var plants_m := GraphicsLevels.floor_plants_m()
	var laid := Vector4(end.x, end.y, plants_m, TreeSpecies.SceneLightingConfig.shadow_max_distance_m())
	if _laid_to_m == laid:
		return
	_laid_to_m = laid
	_hand_over()
	# Without patches the plants' impostors last to the ring's end.
	if _patch_material != null:
		var patch_band := Vector2(plants_m * (1.0 - PATCH_BAND_SHARE), plants_m)
		_patch_material.set_shader_parameter("floor_fade_in_m", patch_band)
		_patch_material.set_shader_parameter("floor_fade_m", end)
		_impostor_material.set_shader_parameter("floor_fade_m", patch_band)
		_far_water_material.set_shader_parameter("floor_fade_m", end)
		TreeSpecies.apply_shadow_range(_patch_material)
		TreeSpecies.apply_shadow_range(_impostor_material)
	if is_instance_valid(_stream):
		_stream.attach_floor(self, get_parent().get_node("SimulationNode"), get_parent().get_node_or_null("Terrain"), _catalogue())

# Both the duff and the distant patch impostors hide the class map up to their fade. Their chunks stay
# resident under it, so closing the map restores the same floor at once.
func _process(_delta: float) -> void:
	visible = not TerrainBiomeDebug.active()

## Another world was loaded: the pack and its meshes stay warm, and nothing drawn for the last one does.
func rebuild_from_simulation_state() -> void:
	if is_instance_valid(_stream):
		_stream.reset_floor()

## Hands the grass the cover of the near chunks to thin under (`StreamNode`, whenever it changed): a
## byte a metre, over the square `bounds` (x, z, width, depth). While chunks blend that is every frame,
## most with the texture's own texels new and no more: a parameter set again would have Godot build each
## grass material's uniforms anew (`RENDER-166`). O(grass draws).
func thin_grass(mask: Texture2D, bounds: Vector4) -> void:
	if mask == _thinned_by and bounds == _thinned_over:
		return
	var grass: Node = get_parent().get_node_or_null("Grass")
	if grass == null:
		return
	tell_grass(grass, mask, bounds, FLOOR_FADE_M, mask != _thinned_by)
	_thinned_by = mask
	_thinned_over = bounds

## Tells every draw of `grass` the square to thin over, and when it `is_new` the `mask` itself and the
## distances it fades out between.
static func tell_grass(grass: Node, mask: Texture2D, bounds: Vector4, fade_m: Vector2, is_new: bool) -> void:
	for i in grass.get_child_count():
		var draw := grass.get_child(i) as MultiMeshInstance3D
		var material := draw.material_override as ShaderMaterial if draw != null else null
		if material != null:
			if is_new:
				material.set_shader_parameter("understory_mask", mask)
				material.set_shader_parameter("understory_fade_m", fade_m)
			material.set_shader_parameter("understory_world_bounds", bounds)

## The floor models that become impostors past IMPOSTOR_SWITCH_M: every model a tile set places,
## less the rocks and logs (which keep their reduced model to the ring's end), sorted; an impostor
## layer per model in this order. Reads the pack's tiles.
static func impostor_models() -> PackedStringArray:
	var names := {}
	for set_name in SET_NAMES:
		var data = VegetationPack.json(TILE_DIR + set_name + ".json")
		if data == null:
			continue
		for tile: Dictionary in data["tiles"]:
			for p: Dictionary in tile["placements"]:
				names[p["name"]] = true
	if not names.is_empty():
		for kind: Array in BED_MODELS:
			for name: String in kind:
				if FileAccess.file_exists(VegetationPack.path(TreeSpecies.UNDERSTORY_MODEL_DIR + name + ".glb")):
					names[name] = true
	var models := PackedStringArray()
	for name: String in names:
		if not SHADOW_FORMS.has(name.get_slice("_", 0)):
			models.append(name)
	models.sort()
	return models

## The floor's patches, PATCHES_PER_SET per set in SET_NAMES order, an impostor layer each in this
## order: {"name", "set", "placements": [{"name", "x", "z", "yaw", "size"}]}, positions relative to
## the patch's centre in world axes. A patch takes the plants whose foot lies in its square, less
## the rocks and logs. Reads the pack's tiles.
static func patch_layouts() -> Array:
	var layouts := []
	for set_name in SET_NAMES:
		var data = VegetationPack.json(TILE_DIR + set_name + ".json")
		if data == null:
			continue
		var tiles: Array = data["tiles"]
		for k in PATCHES_PER_SET:
			var square: int = PATCH_SQUARES[k]
			var lo := Vector2(square % 4, square / 4) * PATCH_M - Vector2.ONE * 6.0
			var centre := lo + Vector2.ONE * PATCH_M * 0.5
			var placements := []
			for p: Dictionary in (tiles[k % tiles.size()] as Dictionary)["placements"]:
				var name: String = p["name"]
				# Blender plane (x, y) to world (x, -y), as _pack_tiles.
				var xz := Vector2(float(p["x"]), -float(p["y"]))
				if SHADOW_FORMS.has(name.get_slice("_", 0)) or xz.x < lo.x or xz.y < lo.y \
						or xz.x >= lo.x + PATCH_M or xz.y >= lo.y + PATCH_M:
					continue
				placements.append({"name": name, "x": xz.x - centre.x, "z": xz.y - centre.y,
					"yaw": float(p["yaw"]), "size": float(p["size"])})
			layouts.append({"name": "%s_%d" % [set_name, k], "set": set_name,
				"placements": placements})
	return layouts

## The floor's groups (VEG-56): every GROUP_M square of each GROUP_SET tile, an impostor layer each
## in this order (tile, then square, row-major from the tile's -x, -z corner), as patch_layouts
## gives them. A group stands where its tile's plants stand, so it draws the plants it replaces.
static func group_layouts() -> Array:
	var layouts := []
	var side := int(TILE_M / GROUP_M)
	var data = VegetationPack.json(TILE_DIR + GROUP_SET + ".json")
	if data == null:
		return layouts
	for t in (data["tiles"] as Array).size():
		var squares := []
		for square in side * side:
			squares.append([])
		for p: Dictionary in (data["tiles"][t] as Dictionary)["placements"]:
			if SHADOW_FORMS.has(String(p["name"]).get_slice("_", 0)):
				continue
			# Blender plane (x, y) to world (x, -y), as _pack_tiles.
			var xz := Vector2(float(p["x"]), -float(p["y"]))
			var cell := _tile_square(xz)
			var centre := (Vector2(cell) + Vector2(0.5, 0.5)) * GROUP_M - Vector2.ONE * TILE_M * 0.5
			(squares[cell.y * side + cell.x] as Array).append({"name": p["name"],
				"x": xz.x - centre.x, "z": xz.y - centre.y,
				"yaw": float(p["yaw"]), "size": float(p["size"])})
		for square in side * side:
			layouts.append({"name": "%s_%d_%02d" % [GROUP_SET, t, square], "set": GROUP_SET,
				"placements": squares[square]})
	return layouts

# The GROUP_M square of its tile a tile-local point lies in.
static func _tile_square(local: Vector2) -> Vector2i:
	var last := int(TILE_M / GROUP_M) - 1
	return Vector2i(((local + Vector2.ONE * TILE_M * 0.5) / GROUP_M).floor()).clampi(0, last)

func _pack_tiles(data: Dictionary) -> Array:
	var tiles := []
	for tile: Dictionary in data["tiles"]:
		var model := PackedInt32Array()
		var x := PackedFloat32Array()
		var z := PackedFloat32Array()
		var yaw := PackedFloat32Array()
		var size := PackedFloat32Array()
		var kept := PackedInt32Array()
		for p: Dictionary in tile["placements"]:
			var name: String = p["name"]
			# The bed lattice places the water's plants.
			if _water_kind(name) > 0:
				continue
			var index := _model_index(name)
			if SHADOW_FORMS.has(name.get_slice("_", 0)):
				kept.append(model.size())
			model.append(index)
			# Blender plane (x, y) to world (x, -y).
			x.append(float(p["x"]))
			z.append(-float(p["y"]))
			yaw.append(float(p["yaw"]))
			size.append(float(p["size"]))
		# "kept": the placements of rocks, bedrock and logs, all a chunk past the patches draws.
		tiles.append({"model": model, "x": x, "z": z, "yaw": yaw, "size": size, "kept": kept})
	return tiles

# The index of a floor model, added on its first use.
func _model_index(name: String) -> int:
	var index := _models.find(name)
	if index < 0:
		index = _models.size()
		_models.append(name)
	return index

# BED_MODELS as model indices, those the pack holds.
func _index_bed_models() -> void:
	_bed_models.clear()
	for kind: Array in BED_MODELS:
		var indices := PackedInt32Array()
		for name: String in kind:
			if FileAccess.file_exists(VegetationPack.path(TreeSpecies.UNDERSTORY_MODEL_DIR + name + ".glb")):
				indices.append(_model_index(name))
		_bed_models.append(indices)

# What the floor is laid out from and drawn with (`StreamNode.attach_floor`): the models by number,
# which of their levels each band draws, and the sets' tiles, patches and colours; then every mesh and
# material the draws take, and how far the levels reach. Two entries a model are its full mesh's and
# its reduced one's.
func _catalogue() -> Dictionary:
	var flags := PackedByteArray()
	var cards := PackedFloat32Array()
	var sways := PackedFloat32Array()
	# Plain arrays: the simulation takes no typed ones.
	var bounds := []
	var ends := PackedFloat32Array()
	var casts := PackedByteArray()
	var open := PackedByteArray()
	var mesh_sways := PackedFloat32Array()
	var meshes: Array[RID] = []
	for name in _models:
		var form := name.get_slice("_", 0)
		flags.append(int(LIES_FLAT.has(form)) | int(form == "rock") << 1 | int(SURFACE_FORMS.has(form)) << 2)
		cards.append(_impostor_layers.get(name, -1))
		sways.append(_sway_height(name + "_lod1") if _impostor_layers.has(name) else 0.0)
		casts.append(int(SHADOW_FORMS.has(form) or WATER_SHADOW_FORMS.has(form)))
		open.append(int(OPEN_FORMS.has(form)))
		for mesh: String in [name, name + "_lod1"]:
			bounds.append(_mesh(mesh).get_aabb())
			ends.append(_level_end_m(mesh))
			mesh_sways.append(_sway_height(mesh))
			meshes.append(_mesh(mesh).get_rid())
	# The plants' card and the patches', then the materials of the cards, the water's, the far water's
	# and the duff.
	for quad: QuadMesh in [_impostor_quad, _patch_quad]:
		meshes.append(quad.get_rid() if quad != null else RID())
	var materials: Array[RID] = []
	for material: Material in [_impostor_material,
			_water_impostor_material if _water_impostor_material != null else _impostor_material,
			_far_water_material, _duff_material()]:
		materials.append(material.get_rid() if material != null else RID())
	var levels := []
	var bands := _bands_m()
	for band in bands.size() + 1:
		var drawn := PackedByteArray()
		for name in _models:
			drawn.append(_levels(name, band))
		levels.append(drawn)
	var tiles := []
	var patches := []
	var duff := PackedColorArray()
	for set_name: String in SET_NAMES:
		tiles.append(_sets.get(set_name, []))
		patches.append(PackedInt32Array(_patch_sets.get(set_name, [])))
		duff.append_array(PackedColorArray(DUFF[set_name]))
	return {"flags": flags, "cards": cards, "sways": sways, "bounds": bounds, "ends": ends, "levels": levels,
		"patched_from": bands.size() if not _patch_sets.is_empty() else levels.size(),
		"tiles": tiles, "patches": patches, "duff": duff, "beds": Array(_bed_models.slice(1), TYPE_NIL, &"", null),
		"groups_from": _group_first, "far_water": _far_water_material != null,
		"casts": casts, "open_sky": open, "mesh_sways": mesh_sways, "meshes": meshes, "materials": materials,
		"patch_material": _patch_material if not _patch_sets.is_empty() else null,
		"bands_m": PackedFloat32Array(bands), "near_m": REDUCED_M,
		"far_m": GraphicsLevels.floor_end_m().y}

# The switches between the chunks' levels, ascending: the models', then the patches'.
static func _bands_m() -> Array[float]:
	var bands := MODEL_BANDS_M.duplicate()
	if _models_m() > bands[-1]:
		bands.append(_models_m())
	bands.append(GraphicsLevels.floor_plants_m())
	return bands

# The levels a plant draws in a chunk of `band`: the full model while the chunk's nearest point
# lies inside its switch, the reduced one unless its impostor has taken over, and its impostor if
# it has one.
func _levels(name: String, band: int) -> int:
	var nearest: float = 0.0 if band == 0 else _bands_m()[band - 1]
	var form := name.get_slice("_", 0)
	var patched := not _patch_sets.is_empty()
	var impostor := _impostor_layers.has(name)
	var water_kept := patched and WATER_FORMS.has(form) and impostor
	if band == _bands_m().size() and patched and not SHADOW_FORMS.has(form) and not water_kept:
		return 0
	var levels := FULL if nearest < _switch_m(name) else 0
	if not impostor or nearest < _impostor_switch_m(name):
		levels |= REDUCED
	if impostor:
		levels |= WATER_CARD if water_kept else CARD
	return levels

# The plant's switch from full to reduced model.
static func _switch_m(name: String) -> float:
	if name.begins_with("shore_"):
		return SHORE_SWITCH_M
	return LARGE_SWITCH_M if SHADOW_FORMS.has(name.get_slice("_", 0)) else SMALL_SWITCH_M

# The plant's switch from reduced model to impostor, if it has one.
static func _impostor_switch_m(name: String) -> float:
	if _shore_blade(name):
		return SHORE_BLADE_SWITCH_M
	var form := name.get_slice("_", 0)
	return LITTER_SWITCH_M if LITTER_FORMS.has(form) else _models_m() if COVER_FORMS.has(form) else IMPOSTOR_SWITCH_M

# Where the land's plants turn from their reduced models to their impostors: where the patches begin
# to take over, and never nearer than IMPOSTOR_SWITCH_M.
static func _models_m() -> float:
	return maxf(IMPOSTOR_SWITCH_M, GraphicsLevels.floor_plants_m() * (1.0 - PATCH_BAND_SHARE))

static func _shore_blade(name: String) -> bool:
	return SHORE_BLADES.has("_".join(name.split("_").slice(0, 2)))

# The floor bake's texture arrays, bounds and views; none when the pack has no floor bake.
func _load_impostors() -> void:
	if not FileAccess.file_exists(VegetationPack.path(IMPOSTOR_FILE)):
		return
	var metadata: Dictionary = VegetationPack.json(IMPOSTOR_FILE)
	var layers: Array = metadata["layers"]
	var material := ShaderMaterial.new()
	material.shader = IMPOSTOR_SHADER
	for channel in ["albedo", "normal"]:
		var images: Array[Image] = []
		for model: String in layers:
			images.append(VegetationPack.texture("impostors/floor_impostor_%s_%s.dds"
				% [model, channel]).get_image())
		var array := Texture2DArray.new()
		if array.create_from_images(images) != OK:
			push_error("Understory floor: the floor impostor %s array did not build" % channel)
			return
		material.set_shader_parameter(channel + "_atlas", array)
	# Row per layer: 64 view rectangles, the bounds centre and diameter, and the source material's
	# specular, roughness and backlight, and the band it takes over in (floor_impostor.gdshader
	# layer_data).
	var data := Image.create(67, layers.size(), false, Image.FORMAT_RGBAF)
	for row in layers.size():
		var model: Dictionary = metadata["models"][layers[row]]
		for view in 64:
			var rect: Array = model["frame_bounds"][view]
			data.set_pixel(view, row, Color(rect[0], rect[1], rect[2], rect[3]))
		var centre: Array = model["centre"]
		data.set_pixel(64, row, Color(centre[0], centre[1], centre[2], model["size"]))
		var cards := CARD_FORMS.has(String(layers[row]).get_slice("_", 0))
		# The lake's blades pass the light their near models do (WATER_PLANT_TRANSMISSION).
		var blades := OPEN_FORMS.has(String(layers[row]).get_slice("_", 0))
		data.set_pixel(65, row, Color(0.0, 1.0, 1.0, 8.0) if cards
			else Color(0.5, 0.92, WATER_TRANSMISSION if blades else 0.0, 8.0))
		var stems := WATER_SHADOW_FORMS.has(String(layers[row]).get_slice("_", 0)) or _shore_blade(layers[row])
		data.set_pixel(66, row, Color(0.0, 0.0, 1.0 if stems else 0.0))
	_impostor_data = data
	_impostor_rows = ImageTexture.create_from_image(data)
	material.set_shader_parameter("layer_data", _impostor_rows)
	material.set_shader_parameter("floor_fade_m", FLOOR_FADE_M)
	material.set_shader_parameter("picture_gain", PICTURE_GAIN)
	_impostor_material = material
	# The shader places the quad's corners; the mesh's size only bounds the plants for culling.
	_impostor_quad = QuadMesh.new()
	_impostor_quad.size = Vector2(3.0, 3.0)
	for row in layers.size():
		_impostor_layers[layers[row]] = row

# The patch bake's texture arrays, bounds and views; none when the pack has no patch bake. With
# one, the plants' impostors end where the patches take over.
func _load_patches() -> void:
	if _impostor_material == null or not FileAccess.file_exists(VegetationPack.path(PATCH_FILE)):
		return
	var metadata: Dictionary = VegetationPack.json(PATCH_FILE)
	# Per array layer: its texture stem, its bake's bounds and views, and its layout.
	var layers := []
	var layouts := {}
	for layout: Dictionary in patch_layouts():
		layouts[layout["name"]] = layout
	# The groups (VEG-56) replace their sets' patches: a mixed block scatters groups instead.
	var grouped := _group_bake()
	for patch: String in metadata["layers"]:
		var layout: Dictionary = layouts.get(patch, {})
		if not grouped.is_empty() and layout.get("set", "") == GROUP_SET:
			continue
		layers.append({"stem": "floor_patch_" + patch, "bake": metadata["patches"][patch],
			"layout": layout})
	if not grouped.is_empty():
		_group_first = layers.size()
	for layout: Dictionary in grouped.get("layouts", []):
		layers.append({"stem": "floor_group_" + layout["name"],
			"bake": grouped["groups"][layout["name"]], "layout": layout})
	var material := ShaderMaterial.new()
	material.shader = PATCH_SHADER
	for channel in ["albedo", "normal"]:
		var images: Array[Image] = []
		for entry: Dictionary in layers:
			images.append(VegetationPack.texture("impostors/%s_%s.dds"
				% [entry["stem"], channel]).get_image())
		var array := Texture2DArray.new()
		if array.create_from_images(images) != OK:
			push_error("Understory floor: the floor patch %s array did not build" % channel)
			return
		material.set_shader_parameter(channel + "_atlas", array)
	var data := Image.create(67, layers.size(), false, Image.FORMAT_RGBAF)
	for row in layers.size():
		var patch: Dictionary = layers[row]["bake"]
		var views: int = patch["frame_bounds"].size()
		for view in views:
			var rect: Array = patch["frame_bounds"][view]
			data.set_pixel(view, row, Color(rect[0], rect[1], rect[2], rect[3]))
		var centre: Array = patch["centre"]
		data.set_pixel(64, row, Color(centre[0], centre[1], centre[2], patch["size"]))
		# The response of its plants' materials (see _load_impostors), by their share of cards.
		var layout: Dictionary = layers[row]["layout"]
		var placements: Array = layout.get("placements", [])
		var cards := 0.0
		for p: Dictionary in placements:
			if CARD_FORMS.has(String(p["name"]).get_slice("_", 0)):
				cards += 1.0
		var share := cards / maxf(placements.size(), 1.0)
		var answer := Color(0.5, 0.92, 0.0).lerp(Color(0.0, 1.0, 1.0), share)
		if layout.get("set", "") == "lakeshore":
			answer = Color(0.5, 0.92, WATER_TRANSMISSION)
		answer.a = sqrt(float(views))
		data.set_pixel(65, row, answer)
		data.set_pixel(66, row, PATCH_GAIN.get(layout.get("set", ""), Color.WHITE))
		(_patch_sets.get_or_add(layout.get("set", ""), []) as Array).append(row)
	material.set_shader_parameter("layer_data", ImageTexture.create_from_image(data))
	# Both sides choose the same lattice cell despite jittered roots; apply_graphics_settings says
	# where they hand over and end.
	material.set_shader_parameter("handoff_cell_m", PATCH_STEP_M)
	# Patches reach past the near shadow cascades: they take the trees' shadows and, past them,
	# the canopy shade the trees' impostors take (apply_graphics_settings says from where).
	material.set_shader_parameter("canopy_shade",
		TreeSpecies.SceneLightingConfig.canopy_shade_strength())
	material.set_shader_parameter("ground_shadow_ambient", TreeSpecies.SceneLightingConfig.GROUND_SHADOW_AMBIENT)
	_impostor_material.set_shader_parameter("ground_shadow_ambient", TreeSpecies.SceneLightingConfig.GROUND_SHADOW_AMBIENT)
	_patch_material = material
	_patch_quad = QuadMesh.new()
	_patch_quad.size = Vector2(4.0, 4.0)
	_water_impostor_material = _impostor_material.duplicate()
	_far_water_material = _impostor_material.duplicate()
	_far_water_material.set_shader_parameter("floor_fade_in_m", FLOOR_FADE_M)
	_impostor_material.set_shader_parameter("handoff_cell_m", PATCH_STEP_M)
	for water: ShaderMaterial in [_water_impostor_material, _far_water_material]:
		water.set_shader_parameter("open_sky_share", 1.0)
		water.set_shader_parameter("alpha_cut", WATER_ALPHA_CUT)
		water.set_shader_parameter("ground_shadow_ambient", TreeSpecies.SceneLightingConfig.GROUND_SHADOW_AMBIENT)
	_water_impostor_material.set_shader_parameter("handoff_cell_m", -BED_STEP_M)
	_far_water_material.set_shader_parameter("handoff_cell_m", -BED_STEP_M)
	# The ground under the floor, one layer per set (terrain_surface.gdshaderinc
	# understory_ground_detail).
	var grounds: Array[Image] = []
	for set_name: String in SET_NAMES:
		grounds.append(VegetationPack.texture("impostors/floor_ground_%s.dds" % set_name).get_image())
	_ground = Texture2DArray.new()
	if _ground.create_from_images(grounds) != OK:
		push_error("Understory floor: the floor ground array did not build")
		return
	RenderingServer.global_shader_parameter_set(&"understory_ground", _ground)

# The pack's group bake with its layouts, when every layer the tiles call for is there; else empty,
# and the floor keeps its patches.
func _group_bake() -> Dictionary:
	if not FileAccess.file_exists(VegetationPack.path(GROUP_FILE)):
		return {}
	var metadata: Dictionary = VegetationPack.json(GROUP_FILE)
	var layouts := group_layouts()
	var names := layouts.map(func(layout: Dictionary) -> String: return layout["name"])
	if names != metadata["layers"]:
		push_error("Understory floor: the floor group bake does not match the tiles")
		return {}
	metadata["layouts"] = layouts
	return metadata

# The camera distance past which a level keeps none of its plants (floor_fade.gdshaderinc): the
# full model's switch, and a reduced model's impostor switch; 0 for the levels that last to the
# ring's end.
func _level_end_m(key: String) -> float:
	if not key.ends_with("_lod1"):
		return _switch_m(key)
	return _impostor_switch_m(key) if _impostor_layers.has(key.trim_suffix("_lod1")) else 0.0

func _mesh(name: String) -> ArrayMesh:
	if _meshes.has(name):
		return _meshes[name]
	var mesh: ArrayMesh
	if CARD_FORMS.has(name.get_slice("_", 0)):
		mesh = TreeSpecies._authored_mesh(TreeSpecies.UNDERSTORY_MODEL_DIR, "understory.json",
			name, TreeSpecies.SHRUB_SWAY_PER_M)
	else:
		var form := name.get_slice("_", 0)
		mesh = TreeSpecies._understory_opaque(name, "solid" if SHADOW_FORMS.has(form) \
			else "litter" if LITTER_FORMS.has(form) else "cover" if COVER_FORMS.has(form) else "fade")
	# The floor's own materials, one per form (or opaque kind) and level: no other drawing shares
	# them, and the models sharing one share their switch, but for the bank's (`VEG-67`). A full model ends over its switch band
	# and its reduced model starts there; a reduced rock or log keeps to the ring unthinned.
	var reduced := name.ends_with("_lod1")
	var switch := _switch_m(name)
	var band := Vector2(switch - SWITCH_BAND_M, switch)
	var thins := not SHADOW_FORMS.has(name.get_slice("_", 0))
	for surface in mesh.get_surface_count():
		var material := mesh.surface_get_material(surface) as ShaderMaterial
		if material == null:
			continue
		if not reduced:
			material.set_shader_parameter("floor_fade_m", band)
			continue
		material.set_shader_parameter("floor_fade_in_m", band)
		if not thins:
			continue
		material.set_shader_parameter("floor_fade_m", _reduced_band_m(name.trim_suffix("_lod1")))
	_meshes[name] = mesh
	return mesh

# The band over which a reduced model ends: where its impostor takes over, or the ring's end.
func _reduced_band_m(base: String) -> Vector2:
	var end := _impostor_switch_m(base)
	return Vector2(end - SWITCH_BAND_M, end) if _impostor_layers.has(base) else FLOOR_FADE_M

# Tells the impostors and the reduced models made so far where the one takes over from the other.
func _hand_over() -> void:
	for base: String in _impostor_layers:
		var band := _reduced_band_m(base)
		var row: int = _impostor_layers[base]
		_impostor_data.set_pixel(66, row, Color(band.x, band.y, _impostor_data.get_pixel(66, row).b))
		var mesh: ArrayMesh = _meshes.get(base + "_lod1")
		for surface in mesh.get_surface_count() if mesh != null else 0:
			var material := mesh.surface_get_material(surface) as ShaderMaterial
			if material != null:
				material.set_shader_parameter("floor_fade_m", band)
	if _impostor_rows != null:
		_impostor_rows.update(_impostor_data)

# A mesh's height in its model's metres when its form sways (SWAY_FORMS), else 0: the floor's
# opaque material bends it by its share of this (floor_sway_height_m). Once per mesh.
func _sway_height(mesh_name: String) -> float:
	if not _sway_heights.has(mesh_name):
		var base := mesh_name.trim_suffix("_lod1")
		_sway_heights[mesh_name] = _mesh(mesh_name).get_aabb().end.y \
			if SWAY_FORMS.has(base.substr(0, base.rfind("_"))) else 0.0
	return _sway_heights[mesh_name]

# The duff material: the lit window material, its colour turning with distance to the set's far
# colour (carried in UV and UV2.x) times the floor's baked ground of the set (layer in UV2.y,
# understory_ground.gdshaderinc), the same ground the terrain draws past the rings, so the
# slivers between patches show the floor's structure, not a flat colour.
static func _duff_material() -> Material:
	if _duff_surface != null:
		return _duff_surface
	var material := StandardMaterial3D.new()
	material.cull_mode = BaseMaterial3D.CULL_DISABLED
	material.vertex_color_use_as_albedo = true
	material.roughness = 1.0
	material.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA_HASH
	# Use the floor shader variant so duff carries the same terrain cursor as plants.
	var lit: ShaderMaterial = TreeSpecies.WindowMaterials.create(material, false,
		TreeSpecies.WindowMaterials.DEFAULT_BRIGHTNESS, Vector2.ZERO, false, true)
	var shader := Shader.new()
	shader.code = lit.shader.code.replace("#define WINDOW_FLOOR_FADE",
		"#define WINDOW_FLOOR_FADE\n#define FLOOR_DUFF").replace("	base *= COLOR;",
		"	vec2 duff_xz = (INV_VIEW_MATRIX * vec4(VERTEX, 1.0)).xz;\n"
		+ "	if (!floor_published(duff_xz)) { discard; }\n"
		+ "	vec2 duff_uv = duff_xz / UNDERSTORY_TILE_M;\n"
		+ "	vec3 duff_far = vec3(UV, UV2.x) * understory_ground_layer_detail(int(UV2.y + 0.5), duff_xz,"
		+ " dFdx(duff_uv), dFdy(duff_uv));\n"
		+ "	base *= vec4(mix(COLOR.rgb, duff_far, smoothstep(far_band.x, far_band.y, length(VERTEX))),"
		+ " COLOR.a * (1.0 - smoothstep(floor_fade.x, floor_fade.y, length(VERTEX))));").replace(
		"void fragment() {", "#include \"res://scripts/shaders/understory_ground.gdshaderinc\"\n"
		+ "uniform vec2 far_band;\nuniform vec2 floor_fade;\nvoid fragment() {")
	if shader.code == lit.shader.code:
		push_error("Understory floor: the duff shader patch no longer applies")
	lit.shader = shader
	lit.set_shader_parameter("far_band", FAR_BAND_M)
	lit.set_shader_parameter("floor_fade", FLOOR_FADE_M)
	_duff_surface = lit
	return lit

# 0 for a land form, 1 for a water form on the bed, 2 for one at the surface, by the first slice
# of its model name.
static func _water_kind(model_name: String) -> int:
	var form := model_name.get_slice("_", 0)
	if not WATER_FORMS.has(form):
		return 0
	return 2 if SURFACE_FORMS.has(form) else 1
