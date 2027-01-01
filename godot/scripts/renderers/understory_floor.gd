# SPDX-License-Identifier: GPL-3.0-or-later

## The forest floor around the camera: seamless 12 m tiles of 3D ground cover
## (tools/understory_tiles.py, one file per floor set in the vegetation pack's understory/tiles)
## stamped over CHUNK_M chunks wherever the biome map has forest floor and trees stand.
##
## The simulation reads the world for each chunk and lays it out in the background
## (request_floor_layout): which plants stand where, their draws' buffers, the duff and the grass's
## mask. What grows where is written there (vegetation_api/floor_layout/rules.rs). This script loads
## the pack (_catalogue), chooses the chunks, and makes and fades their draws.
##
## Levels: each plant draws its full model out to its own switch distance (_switch_m: SMALL_SWITCH_M
## for the low cover, LARGE_SWITCH_M for rocks and logs) and its reduced model beyond, handing over
## plant by plant over SWITCH_BAND_M (floor_fade.gdshaderinc). Past IMPOSTOR_SWITCH_M a plant with
## a baked impostor
## (impostor_models; the vegetation pack's impostors/floor_impostors.json) draws that instead, one
## quad, handing over the same way. Past PATCH_SWITCH_M the plants give way to patches
## (patch_layouts): PATCH_M squares cut from the tiles, each baked as one impostor
## (impostors/floor_patches.json), scattered PATCH_STEP_M apart at any turn and overlapping by
## their ragged edges (floor_impostor.gdshaderinc) over FAR_CHUNK_M chunks out to
## PATCH_END_M, where they dissolve by their distance from the camera into the ground the terrain
## draws (understory_ground). Rocks and logs keep their reduced model to REDUCED_M, and the duff
## thins out over FLOOR_FADE_M. Without a patch bake the plants' impostors last to FLOOR_FADE_M.
## No patch carries the water's plants: the far chunks lay their impostors over the field's beds
## instead, and past them the water takes the beds' colour
## (water_plant_tint.gd).
## A chunk carries the levels its plants can show from its nearest point (its band), so a chunk
## that straddles a switch carries both and the shader keeps one per plant. A level that ends at a
## set distance (_level_end_m) draws per 12 m tile, each hidden by its visibility range once all
## its plants lie past the end, so the full models drawn follow the switch's disc rather than the
## chunks that touch it. Near and far chunks build incrementally from one queue, nearest first,
## BUILD_BUDGET_US per frame (CATCH_UP_BUDGET_US while plants inside the patch switch are
## missing). Above their range the chunks hide rather than go, so a zoom back in shows them at
## once. The grass thins under the floor by the field's share (grass.gdshader floor_ground), with
## which the near chunks' cover mask agrees (understory_mask).
extends Node3D

const TerrainBiomeDebug := preload("res://scripts/renderers/terrain_biome_debug.gd")

const TreeSpecies := preload("res://scripts/renderers/tree_species.gd")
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
# How far a water edit moves the field (plants.rs FETCH_REACH_M): a chunk with water keys its
# revision over this much around it.
const FIELD_REACH_M := 512.0
# Forms that bend in the wind as the grass does (vegetation_wind.gdshaderinc floor_wind_bend), by
# their model name less its index: the lakeshore's upright plants. The heath's dwarf shrubs are
# stiff woody mats a hand high, which a grass's bend would move by under a centimetre; the
# forest floor's bilberry and fern sway already through their card material
# (TreeSpecies.SHRUB_SWAY_PER_M). Lilies float and move only under a helicopter (rotor_wind_float).
const SWAY_FORMS := ["shore_reed", "shore_sedge", "shore_meadowsweet", "shore_gale",
	"shore_willow", "shore_green", "shore_loosestrife", "reed", "clubrush", "fensedge"]
# Floor weights and the class-to-set mapping live in biome_api/floor.rs.
const SET_NAMES := ["mesic", "dry_heath", "rocky", "spruce_mire", "pine_mire", "herb_rich", "lakeshore"]
# A whole number of the 12 m tiles. Small, so the full models' share of a chunk that straddles
# the small switch stays small.
const CHUNK_M := 24.0
const SOLID_CELL_M := 4.0
# Switch distances from full to reduced models, scaled by size as plant LOD is (a fern switches
# near, a boulder far): the hand-high cover at SMALL_SWITCH_M, rocks and logs at LARGE_SWITCH_M.
const SMALL_SWITCH_M := 12.0
const LARGE_SWITCH_M := 36.0
const SWITCH_BAND_M := 3.0
# Past this a plant with an impostor draws it instead of its reduced model: just short of the patch
# switch, as a leafy plant's impostor nearer is a flat blob. The litter's switches at
# LITTER_SWITCH_M: half the floor's reduced triangles, and specks that far off either way.
const IMPOSTOR_SWITCH_M := 36.0
const LITTER_SWITCH_M := 16.0
# The bank's plants switch nearer, as the strip holds many: to the reduced model, and its thin
# blades, whose impostor keeps their cover (STEM_M), to that.
const SHORE_SWITCH_M := 8.0
const SHORE_BLADE_SWITCH_M := 24.0
const SHORE_BLADES := ["shore_sedge", "shore_green", "shore_reed"]
const LITTER_FORMS := ["litter", "duff"]
# A water form's impostor past the patch switch: no patch carries the water's plants (the patch
# bake lays a set's land plants), so a lily or reed keeps its impostor to the ring's end, drawn
# with a material that fades at FLOOR_FADE_M instead of at the patch switch. Its draw's number
# (take_floor_layout `draw`).
const WATER_CARDS := -2
# The levels a plant may draw at (_levels).
const FULL := 1
const REDUCED := 2
const CARD := 4
const WATER_CARD := 8
const IMPOSTOR_FILE := "impostors/floor_impostors.json"
# Past this a plant gives way to its patch (rocks and logs excepted), handing over by distance
# over the last PATCH_BAND_M before it.
const PATCH_SWITCH_M := 40.0
const PATCH_BAND_M := 8.0
# A patch: a PATCH_M square of a tile's plants. PATCHES_PER_SET squares of each set, at
# PATCH_SQUARES of the tile's 4 x 4 (row-major from the tile's -x, -z corner), from its tiles in
# turn: spread over the tiles so the patches differ.
const PATCH_M := 3.0
# Patches stand PATCH_STEP_M apart, each moved a little from its cell's centre
# and turned by any angle, so the rounded squares the shader keeps of them overlap without a
# lattice. On a PATCH_M grid at quarter turns the squares met edge to edge, and the six squares
# of a set repeated as a visible grid. A whole number of steps a FAR_CHUNK_M.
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
# Where the patches dissolve, as the scatter of a scanned-forest renderer draws its sub-2 m plants
# to 220 m plus 130 m per metre of height, the last fifth dissolving: the floor's patches stand
# under 0.4 m.
const PATCH_END_M := Vector2(216.0, 270.0)
const FAR_CHUNK_M := 96.0
const FAR_STEP_M := 1.5
const PATCH_FILE := "impostors/floor_patches.json"
# Chunk bands: a chunk whose nearest point lies beyond a switch draws no level that ends there.
const BANDS_M := [SMALL_SWITCH_M, LITTER_SWITCH_M, LARGE_SWITCH_M, PATCH_SWITCH_M]
# Puts a rebuild that only drops hidden detail after every other near and far build.
const TRIM_LAST_M := 1.0e6
const REDUCED_M := 90.0
# The band over which the plants and the duff thin out by their distance from the camera, ending
# inside REDUCED_M, so the ring ends in a fray rather than the chunks' straight sides
# (floor_fade.gdshaderinc).
const FLOOR_FADE_M := Vector2(74.0, 88.0)
const BUILD_BUDGET_US := 3000
const CATCH_UP_BUDGET_US := 9000
# Chunks asked for and not published yet: enough that the background never waits for a frame.
const JOBS := 5
# How far the sets' borders wander (floor_layout/rules.rs), so how far past a chunk its biome is read.
const BORDER_JITTER_M := 3.5
const MASK_TEXEL_M := 1.0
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

# Four bits per child, four children per float. Bit 3 marks an outgoing child.
const FADE_STEPS := 4
# A chunk the camera will have left in this time is not started (_leaves): it takes six frames or
# more to lay out and fade in, and in a sweep over the map, where it is gone before anyone could look
# at it, reading, publishing and freeing them was 2 to 3 ms of every frame (`RENDER-135`).
const STAY_S := 0.25
# The x of the key _next_chunk and _next_far answer when nothing is wanted.
const NO_CHUNK := 1 << 30

# Godot's range sphere can overlap a slope when every root in the tile
# is already beyond the shader cut. Bound the same roots, before sway.
class RangedDraw:
	extends MultiMeshInstance3D
	var roots: AABB
	var end_squared: float
	var in_range := true

	func update_range(eye: Vector3) -> void:
		var nearest := eye.clamp(roots.position, roots.end)
		var show_draw := nearest.distance_squared_to(eye) <= end_squared
		if in_range != show_draw:
			in_range = show_draw
			visible = show_draw

class Chunk:
	var ranged: Array[RangedDraw] = []
	var stale_cover := false
	var duff: MeshInstance3D
	var retiring_duff: MeshInstance3D
	var soil_step := FADE_STEPS
	var progress := FADE_STEPS
	var detail_from := 0.0
	var outgoing: Node3D
	var previous_land := false
	var previous_water := false
	var key: Vector2i
	var level := -1
	## The loose stones too big to drive over, by SOLID_CELL_M square (solid_stones_at).
	var solid := {}
	var individuals := false
	var node: Node3D
	## Grass exclusion per metre. Zero means missing, 1..254 soil, 255 slab.
	var cover: Image
	var previous_cover: Image
	## get_floor_revision over the chunk when its build began.
	var ground_revision := 0
	## Whether its biome grid holds water, so its revision reaches FIELD_REACH_M around it.
	var wet := false
	## get_biome_generation over the biome grid it read, when its build began.
	var biome_generation := 0
	# Unpadded block sum. It advances per written run, independently of
	# the map's stroke counter and the wider rebuild footprint above.
	var soil_generation := 0

# A chunk under way: the simulation reads the world for it and lays it out in the background
# (request_floor_layout), and the main thread makes its draws (_finish, _finish_far).
class Job:
	var far := false
	## Renews a chunk whose world was edited: it goes ahead of the others (_ask).
	var edit := false
	## Its layout's number (request_floor_layout).
	var layout := 0
	## Its ground, biome or need changed: its result is thrown away.
	var stale := false
	var key: Vector2i
	var origin: Vector2
	var level := 0
	var wet := false
	## The revisions when it was asked for, which its reading is never older than:
	## _ground_revision (over the wider square once the chunk proves `wet`) and _biome_generation.
	var ground_revision := 0
	var wet_revision := 0
	var biome_generation := 0
	## The terrain strokes released when it was asked for.
	var strokes := 0
	## The biome stamp a far chunk was read at (_check_biome).
	var revision := 0

## Per set: Array of tiles, each a Dictionary of PackedArrays (model, x, z, yaw, size).
var _sets := {}
var _models: PackedStringArray = []
# Per mesh name, its height when it sways (SWAY_FORMS), else 0 (_sway_height).
var _sway_heights := {}
# Direct-mapped slots cover one complete camera window. Panning one cell
# replaces just the exposed strip. A terrain edit invalidates both windows.
class HeightWindow:
	var side: int
	var samples := PackedVector3Array()

	func _init(radius: float, size: float) -> void:
		side = 2 * ceili(radius / size) + 1
		samples.resize(side * side)
		clear()

	func clear() -> void:
		samples.fill(Vector3.INF)

	func top(key: Vector2i, size: float, sim: Node) -> float:
		var index := posmod(key.y, side) * side + posmod(key.x, side)
		var sample := samples[index]
		if sample.x != key.x or sample.z != key.y:
			var y: float = sim.get_floor_ceiling(Vector2(key) * size, size)
			sample = Vector3(key.x, y, key.y)
			samples[index] = sample
		return sample.y

# Refine only a potential 12 m full-model promotion. A high opposite
# corner of the 24 m square cannot by itself justify all four mesh tiles.
const DETAIL_CELL_M := CHUNK_M / 4.0
var _detail_heights := HeightWindow.new(SMALL_SWITCH_M + CHUNK_M, DETAIL_CELL_M)
var _near_heights := HeightWindow.new(REDUCED_M, CHUNK_M)
var _far_heights := HeightWindow.new(PATCH_END_M.y, FAR_CHUNK_M)
var _height_revision := -1
var _ceiling := INF
var _range_eye := Vector3.INF
# The camera's place last frame, and where it will be STAY_S on at the same speed.
var _last_eye := Vector3.INF
var _eye_ahead := Vector3.ZERO
var _near_shown := true
var _far_shown := true
var _meshes := {}
var _chunks := {}
# The jobs under way, in the order they began, which is the order they publish in.
var _jobs: Array[Job] = []
var _sim: Node
var _terrain: Node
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
## Patch array layers per floor set; empty when the pack has no patch bake.
var _patch_sets := {}
## The first group's array layer; -1 when the pack has no group bake.
var _group_first := -1
var _patch_material: ShaderMaterial
var _patch_quad: QuadMesh
## The floor seen from above per set, for the terrain (global understory_ground).
var _ground: Texture2DArray
## Far chunks by key: {"node": MultiMeshInstance3D or null, "revision": biome revision built at}.
var _far := {}
var _paint_pending := false
var _mask_origin := Vector2(INF, INF)
var _mask_texture: ImageTexture
var _mask_image: Image
var _mask_steps: Array[Image] = []
var _mask_dirty := false
# Whether the mask handed to the grass holds no chunk.
var _mask_blank := false
# Whether terrain strokes stand in the change the draws follow (_stand_on, terrain.gd), and the
# last stroke seen.
var _strokes_pending := false
var _stroke_seen := 0
# What a pass that left nothing to do had seen (_stream): seeing the same again needs no pass.
var _rest_view := []
## Per-frame build time; METRUM_UNDERSTORY_BUDGET_US raises it for stills.
var _budget_us := BUILD_BUDGET_US
# This frame's budget: _budget_us, or the catch-up budget (_process).
var _frame_budget_us := BUILD_BUDGET_US
var _biome_revision := -1
var _stamp := -1
# get_biome_map_installed_revision at the last biome check: a new value is a new map.
var _biome_installed := -1
# get_land_cover_epoch when the chunks were last checked against their ground.
var _land_cover_epoch := -1
var _debug := not OS.get_environment("METRUM_UNDERSTORY_DEBUG").is_empty()
## Debug counters.
var chunks_built := 0
var mesh_warm_us := 0
var instances_drawn := 0
## Main-thread time since the start: the whole frame step, and in it the chunks' readings and their
## publishing.
var frame_us := 0
var ask_us := 0
var publish_us := 0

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
	# The exclusion follows the floor draw. Reuse these metre-cell cuts for
	# all edits so publication needs only blits, with no change to blade rules.
	var side := int(CHUNK_M / MASK_TEXEL_M)
	for step in range(1, FADE_STEPS):
		var cut := Image.create(side + 1, side + 1, false, Image.FORMAT_LA8)
		for y in side:
			for x in side:
				if _hash(x, y) % FADE_STEPS < step:
					cut.set_pixel(x, y, Color.WHITE)
		_mask_steps.append(cut)
	_sim = get_parent().get_node_or_null("SimulationNode")
	_terrain = get_parent().get_node_or_null("Terrain")
	if _debug:
		print("UNDERSTORY floor ready: sim %s" % [_sim != null])
	var budget := OS.get_environment("METRUM_UNDERSTORY_BUDGET_US")
	if budget.is_valid_int():
		_budget_us = int(budget)
	for set_name in SET_NAMES:
		var data = VegetationPack.json(TILE_DIR + set_name + ".json")
		if data == null:
			push_error("Understory floor: tile set %s did not load" % set_name)
			continue
		_sets[set_name] = _pack_tiles(data)
	_index_bed_models()
	_load_impostors()
	_load_patches()
	# Menu pipeline templates do not import the floor GLBs or convert their
	# vertex colours. Prime both levels before the first streaming budget.
	var started := Time.get_ticks_usec()
	for model in _models:
		_mesh(model)
		_mesh(model + "_lod1")
	if not _models.is_empty():
		_duff_material()
	if _sim != null and not _models.is_empty() and not _sim.set_floor_catalogue(_catalogue()):
		push_error("Understory floor: the pack's floor does not fit together")
		# Without one the simulation lays out nothing, so nothing is streamed.
		_sets.clear()
	mesh_warm_us = Time.get_ticks_usec() - started

func _exit_tree() -> void:
	for job in _jobs:
		_sim.cancel_floor_layout(job.layout)
	_jobs.clear()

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

# Epochs and patch generations are local to one world. Keep the pack and its
# meshes warm, but never let a previous world's draws stand in for this one.
func rebuild_from_simulation_state() -> void:
	for key: Vector2i in _chunks.keys():
		_drop(key)
	for entry: Dictionary in _far.values():
		if entry.get("outgoing") != null:
			entry.outgoing.queue_free()
		if entry.node != null:
			entry.node.queue_free()
	_far.clear()
	_drop_jobs()
	_stamp = -1
	_biome_revision = -1
	_biome_installed = -1
	_land_cover_epoch = -1
	_height_revision = -1
	_detail_heights.clear()
	_near_heights.clear()
	_far_heights.clear()
	_mask_dirty = true
	_rest_view.clear()

func _process(_delta: float) -> void:
	var entered := Time.get_ticks_usec()
	_stream()
	frame_us += Time.get_ticks_usec() - entered

# Publishes the chunks laid out since the last frame and asks for the ones the camera wants next. O(chunks in reach), and O(1) while the camera stands
# over a finished floor.
func _stream() -> void:
	var camera := get_viewport().get_camera_3d()
	if _debug and Engine.get_process_frames() % 120 == 0:
		print("UNDERSTORY frame: camera %s sim %s sets %d chunks %d" % [camera != null, _sim != null, _sets.size(), _chunks.size()])
	if camera == null or _sim == null or _sets.is_empty():
		return
	# Both the duff and the distant patch impostors hide the class map up to their fade.
	# Keep their chunks resident so closing the map restores the same floor immediately.
	visible = not TerrainBiomeDebug.active()
	var revision := int(_sim.get_biome_map_revision())
	var stamp := int(_sim.get_biome_edit_generation())
	var source := int(_sim.get_floor_height_revision())
	var view := [camera.global_position, revision, stamp, source, int(_sim.get_land_cover_epoch()),
		_terrain.stroke_number if _terrain != null else 0]
	if view == _rest_view:
		return
	if revision != _biome_revision or stamp != _stamp:
		var was := _stamp
		_stamp = stamp
		_biome_revision = revision
		_check_biome(was)
	_check_ground()
	if _terrain != null and _terrain.stroke_number != _stroke_seen:
		_stroke_seen = _terrain.stroke_number
		_strokes_pending = true
	var eye := Vector2(camera.global_position.x, camera.global_position.z)
	if source != _height_revision:
		_height_revision = source
		_detail_heights.clear()
		_near_heights.clear()
		_far_heights.clear()
		_ceiling = _sim.get_floor_ceiling(Vector2.ZERO, 0.0)
	var height := camera.global_position.y
	var step := camera.global_position - _last_eye if _last_eye.is_finite() else Vector3.ZERO
	_last_eye = camera.global_position
	_eye_ahead = _last_eye + step * STAY_S / maxf(get_process_delta_time(), 0.001)
	var wanted := {}
	# Above the rings the chunks hide rather than go: a zoom back in over the same ground then
	# shows them at once and rebuilds only those whose band changed, each in place.
	if height - _ceiling < REDUCED_M:
		var reach := ceili(REDUCED_M / CHUNK_M)
		var at := Vector2i(floori(eye.x / CHUNK_M), floori(eye.y / CHUNK_M))
		for dz in range(-reach, reach + 1):
			for dx in range(-reach, reach + 1):
				var key := at + Vector2i(dx, dz)
				var d := _chunk_distance(key, eye, height)
				if d < REDUCED_M:
					if d < SMALL_SWITCH_M and not _needs_full(key, eye, height):
						d = SMALL_SWITCH_M
					wanted[key] = _band(d)
	_show_near(not wanted.is_empty())
	for key: Vector2i in _chunks.keys():
		if not wanted.has(key) and _near_shown:
			_drop(key)
	# A build that holds at least the detail its chunk now needs still serves it.
	for job in _jobs:
		if not job.far and wanted.get(job.key, -1) < job.level:
			job.stale = true
	var far_wanted := _far_wanted(eye, height)
	# Near chunks and far chunks share the budget nearest first. A near chunk past the patch
	# switch thins the grass for the patches, so the far chunk under it (whose nearest point is
	# no farther) lands first; the near queue first starved the far one, which left bare ground
	# past the plants for seconds after a zoom in.
	# A stale draw uses the catch-up allowance, and the outgoing draw stays until _finish publishes.
	var started := Time.get_ticks_usec()
	var is_fading := _advance_fades()
	var next := _next_chunk(wanted, eye, height)
	var far_next := _next_far(far_wanted)
	var near_edit: bool = _chunks.has(next) and _chunks[next].level < 0
	var far_edit := _far.has(far_next)
	# After a terrain stroke it still stands right (_stand_on), so its rebuilds take no longer frame.
	_frame_budget_us = maxi(_budget_us, CATCH_UP_BUDGET_US) \
		if (near_edit or far_edit) and not _strokes_pending else _budget_us
	var has_taken := _take_layouts(started, far_wanted)
	var is_next_known := not has_taken
	while Time.get_ticks_usec() - started < _frame_budget_us:
		if not is_next_known:
			next = _next_chunk(wanted, eye, height)
			far_next = _next_far(far_wanted)
		is_next_known = false
		near_edit = _chunks.has(next) and _chunks[next].level < 0
		far_edit = _far.has(far_next)
		if _jobs.size() >= JOBS + int(near_edit or far_edit):
			break
		var near_d := INF
		if wanted.has(next):
			near_d = TRIM_LAST_M if _only_trims(next, wanted) else _chunk_distance(next, eye, height)
		var far_d: float = far_wanted.get(far_next, INF)
		if near_d == INF and far_d == INF:
			break
		# Beyond the individual ring, renew the painted patches before
		# rebuilding the 24 m exclusion lattice under them.
		var painted: bool = far_edit and far_d < REDUCED_M and _far[far_next].get("paint") == _stamp
		var asking := Time.get_ticks_usec()
		if (near_edit and not far_edit) or (near_edit == far_edit and near_d <= far_d \
				and not (painted and near_d >= PATCH_SWITCH_M)):
			_ask(next, wanted[next], false, near_edit)
		else:
			_ask(far_next, 0, true, far_edit)
		ask_us += Time.get_ticks_usec() - asking
	if _near_shown and _range_eye != camera.global_position:
		_range_eye = camera.global_position
		for key: Vector2i in _chunks:
			var chunk: Chunk = _chunks[key]
			for draw: RangedDraw in chunk.ranged:
				draw.update_range(_range_eye)
	if _strokes_pending and _jobs.is_empty() and next.x == NO_CHUNK and far_next.x == NO_CHUNK:
		_strokes_pending = not _terrain.drop_released_strokes()
	_update_mask(eye)
	# A moving camera asks by where it will be (_leaves), so the floor rests from its second still frame.
	var is_done: bool = _jobs.is_empty() and next.x == NO_CHUNK and far_next.x == NO_CHUNK \
		and step == Vector3.ZERO and not is_fading and not has_taken and not _strokes_pending
	_rest_view = view if is_done else []

# Asks for a chunk and notes the revisions its reading will be at least as new as. An `edit` is
# published ahead of the others, which wait for it: the simulation makes JOBS chunks in about a
# frame. O(_jobs).
func _ask(key: Vector2i, level: int, far: bool, edit: bool) -> void:
	var size := FAR_CHUNK_M if far else CHUNK_M
	var job := Job.new()
	job.far = far
	job.edit = edit
	job.key = key
	job.origin = Vector2(key) * size
	job.level = level
	job.ground_revision = _ground_revision(job.origin, size)
	job.wet_revision = _ground_revision(job.origin, size, true)
	job.biome_generation = _biome_generation(job.origin, size)
	job.strokes = _terrain.released_strokes() if _terrain != null else 0
	job.revision = _stamp
	job.layout = _sim.request_floor_layout(key, -1 if far else level,
		_drawn(job.origin, size) if not far or _group_first >= 0 else {})
	var at := _jobs.size()
	while edit and at > 0 and not _jobs[at - 1].edit:
		at -= 1
	_jobs.insert(at, job)

# How the terrain draws each patch a chunk meets, for the plants to stand on it (drawn_ground).
# O(patches it meets).
func _drawn(origin: Vector2, size: float) -> Dictionary:
	if _terrain == null or not _terrain.has_method("drawn_ground"):
		return {}
	var patches := {}
	var first: Vector2i = _terrain.patch_key_at(origin)
	var last: Vector2i = _terrain.patch_key_at(origin + Vector2.ONE * size)
	for z in range(first.y, last.y + 1):
		for x in range(first.x, last.x + 1):
			patches[Vector2i(x, z)] = _terrain.drawn_ground(Vector2i(x, z))
	return {"patches": patches, "half": _terrain.terrain_world_size * 0.5, "span": _terrain.patch_span_m}

# Publishes the chunks that are laid out while the frame's budget lasts, in the order of _jobs: the far
# chunk under a near one lands first, so the first that has not come in holds those after it. One whose
# world changed since it was asked for goes, and its chunk is asked for again. Whether any went or was
# published. O(_jobs).
func _take_layouts(started: int, far_wanted: Dictionary) -> bool:
	for at in range(_jobs.size() - 1, -1, -1):
		if _jobs[at].stale:
			_sim.cancel_floor_layout(_jobs[at].layout)
			_jobs.remove_at(at)
	var has_taken := false
	while not _jobs.is_empty() and Time.get_ticks_usec() - started < _frame_budget_us:
		var publishing := Time.get_ticks_usec()
		var job := _jobs[0]
		var laid: Dictionary = _sim.take_floor_layout(job.layout)
		if laid.is_empty():
			break
		_jobs.pop_front()
		has_taken = true
		if laid.has("gone") or not _serves(job, laid["wet"]):
			continue
		if job.far:
			_finish_far(job, laid, far_wanted.get(job.key, INF))
		else:
			_finish(job, laid)
		publish_us += Time.get_ticks_usec() - publishing
	return has_taken

# Whether a layout still stands, now that it shows whether its chunk is wet: a wet chunk's ground
# reaches farther than _check_ground has looked, and a terrain stroke begun or released since would
# be half in it.
func _serves(job: Job, is_wet: bool) -> bool:
	var size := FAR_CHUNK_M if job.far else CHUNK_M
	job.wet = is_wet
	if job.wet:
		job.ground_revision = job.wet_revision
		if job.wet_revision != _ground_revision(job.origin, size, true):
			return false
	return not _held_under(job.origin, size) \
		and (_terrain == null or job.strokes == _terrain.released_strokes())

# Throws away every chunk under way (_take_layouts collects them).
func _drop_jobs() -> void:
	for job in _jobs:
		job.stale = true

# Whether a build under way will serve the chunk. O(_jobs).
func _under_way(key: Vector2i, far: bool) -> bool:
	for job in _jobs:
		if job.key == key and job.far == far and not job.stale:
			return true
	return false

static func _band(d: float) -> int:
	var band := 0
	for limit: float in BANDS_M:
		if d >= limit:
			band += 1
	return band

# What the simulation lays a chunk out from (set_floor_catalogue): the models by number, which of their
# levels each band draws, and the sets' tiles, patches and colours.
func _catalogue() -> Dictionary:
	var flags := PackedByteArray()
	var cards := PackedFloat32Array()
	var sways := PackedFloat32Array()
	# Plain arrays: the simulation takes no typed ones.
	var bounds := []
	var ends := PackedFloat32Array()
	for name in _models:
		var form := name.get_slice("_", 0)
		flags.append(int(LIES_FLAT.has(form)) | int(form == "rock") << 1 | int(SURFACE_FORMS.has(form)) << 2)
		cards.append(_impostor_layers.get(name, -1))
		sways.append(_sway_height(name + "_lod1") if _impostor_layers.has(name) else 0.0)
		for mesh: String in [name, name + "_lod1"]:
			bounds.append(_mesh(mesh).get_aabb())
			ends.append(_level_end_m(mesh))
	var levels := []
	for band in BANDS_M.size() + 1:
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
		"patched_from": BANDS_M.find(PATCH_SWITCH_M) + 1 if not _patch_sets.is_empty() else levels.size(),
		"tiles": tiles, "patches": patches, "duff": duff, "beds": Array(_bed_models.slice(1), TYPE_NIL, &"", null),
		"groups_from": _group_first, "far_water": _far_water_material != null}

# The levels a plant draws in a chunk of `band`: the full model while the chunk's nearest point
# lies inside its switch, the reduced one unless its impostor has taken over, and its impostor if
# it has one.
func _levels(name: String, band: int) -> int:
	var nearest: float = 0.0 if band == 0 else BANDS_M[band - 1]
	var form := name.get_slice("_", 0)
	var patched := not _patch_sets.is_empty()
	var impostor := _impostor_layers.has(name)
	var water_kept := patched and WATER_FORMS.has(form) and impostor
	if nearest >= PATCH_SWITCH_M and patched and not SHADOW_FORMS.has(form) and not water_kept:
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
	return LITTER_SWITCH_M if LITTER_FORMS.has(name.get_slice("_", 0)) else IMPOSTOR_SWITCH_M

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
		var switch := _impostor_switch_m(layers[row])
		var stems := WATER_SHADOW_FORMS.has(String(layers[row]).get_slice("_", 0)) or _shore_blade(layers[row])
		data.set_pixel(66, row, Color(switch - SWITCH_BAND_M, switch, 1.0 if stems else 0.0))
	material.set_shader_parameter("layer_data", ImageTexture.create_from_image(data))
	material.set_shader_parameter("floor_fade_m", FLOOR_FADE_M)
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
	var data := Image.create(66, layers.size(), false, Image.FORMAT_RGBAF)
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
		(_patch_sets.get_or_add(layout.get("set", ""), []) as Array).append(row)
	material.set_shader_parameter("layer_data", ImageTexture.create_from_image(data))
	# Both sides choose the same lattice cell despite jittered roots.
	var patch_band := Vector2(PATCH_SWITCH_M - PATCH_BAND_M, PATCH_SWITCH_M)
	material.set_shader_parameter("floor_fade_in_m", patch_band)
	material.set_shader_parameter("handoff_cell_m", PATCH_STEP_M)
	material.set_shader_parameter("floor_fade_m", PATCH_END_M)
	# Patches reach past the near shadow cascades: they take the trees' shadows and, past them,
	# the canopy shade the trees' impostors take (tree_species.gd _apply_canopy_shading).
	var receive_end := TreeSpecies.SceneLightingConfig.shadow_max_distance_m() \
		- TreeSpecies.TREE_RECEIVE_MARGIN_M
	material.set_shader_parameter("tree_receive_begin_m", receive_end - TreeSpecies.TREE_RECEIVE_FADE_M)
	material.set_shader_parameter("tree_receive_end_m", receive_end)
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
	_far_water_material.set_shader_parameter("floor_fade_m", PATCH_END_M)
	_impostor_material.set_shader_parameter("floor_fade_m", patch_band)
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

func _chunk_distance(key: Vector2i, eye: Vector2, height: float, size := CHUNK_M) -> float:
	var lo := Vector2(key) * size
	var nearest := eye.clamp(lo, lo + Vector2.ONE * size)
	var window := _near_heights if size == CHUNK_M else _far_heights
	var above := maxf(height - window.top(key, size, _sim), 0.0)
	return sqrt(nearest.distance_squared_to(eye) + above * above)

# Whether the camera, at its present speed, is out of a chunk's reach in STAY_S. O(1).
func _leaves(key: Vector2i, size: float, reach_m: float) -> bool:
	return _chunk_distance(key, Vector2(_eye_ahead.x, _eye_ahead.z), _eye_ahead.y, size) >= reach_m

func _needs_full(key: Vector2i, eye: Vector2, height: float) -> bool:
	for i in 16:
		var cell := key * 4 + Vector2i(i % 4, i / 4)
		var lo := Vector2(cell) * DETAIL_CELL_M
		var nearest := eye.clamp(lo, lo + Vector2.ONE * DETAIL_CELL_M)
		var planar := nearest.distance_squared_to(eye)
		if planar < SMALL_SWITCH_M * SMALL_SWITCH_M:
			var above := maxf(height - _detail_heights.top(cell, DETAIL_CELL_M, _sim), 0.0)
			if planar + above * above < SMALL_SWITCH_M * SMALL_SWITCH_M:
				return true
	return false

# Whether a chunk already holds the detail wanted of it and a rebuild would only drop what its
# shaders hide at this distance.
func _only_trims(key: Vector2i, wanted: Dictionary) -> bool:
	var chunk: Chunk = _chunks.get(key)
	return chunk != null and chunk.level >= 0 and chunk.level < wanted[key]

# Whether a held terrain stroke is changing a square's ground: a build would read half of it.
func _held_under(origin: Vector2, size: float) -> bool:
	return _strokes_pending and _terrain.held_stroke_rect.intersects(Rect2(origin, Vector2.ONE * size), true)

# Tells a draw which terrain strokes its ground has: it follows the later ones until it is rebuilt.
static func _stand_on(draw: GeometryInstance3D, job: Job) -> void:
	draw.set_instance_shader_parameter(&"floor_strokes", job.strokes)

# The nearest chunk that lacks something, else the nearest that holds more than it needs: moving
# on leaves finer chunks behind, and rebuilding those first starved the ground ahead.
func _next_chunk(wanted: Dictionary, eye: Vector2, height: float) -> Vector2i:
	var best := Vector2i(NO_CHUNK, 0)
	var best_d := INF
	for key: Vector2i in wanted:
		var chunk: Chunk = _chunks.get(key)
		if chunk != null and (chunk.level == wanted[key] or chunk.progress < FADE_STEPS):
			continue
		if chunk == null and _leaves(key, CHUNK_M, REDUCED_M):
			continue
		if _under_way(key, false) or _held_under(Vector2(key) * CHUNK_M, CHUNK_M):
			continue
		var d := _chunk_distance(key, eye, height)
		if chunk != null and chunk.level < 0:
			d -= REDUCED_M
		elif _only_trims(key, wanted):
			d += TRIM_LAST_M
		if d < best_d:
			best_d = d
			best = key
	return best

# A new biome map (a world load, a rederivation) restamps every chunk, nearest first. A brush
# stroke or its undo restamps only the chunks whose biome grid it changed: each compares
# get_biome_generation over the grid it read (O(generation blocks) a chunk) and the rest keep
# their draw, a far chunk current at revision `was` taking the new one as its own (one marked stale
# by its ground stays stale). A build under way restarts only if the stroke reached it.
func _check_biome(was: int) -> void:
	var installed := int(_sim.get_biome_map_installed_revision())
	if installed != _biome_installed:
		_biome_installed = installed
		for entry: Dictionary in _far.values():
			entry["revision"] = -1
		for chunk: Chunk in _chunks.values():
			chunk.level = -1
		_drop_jobs()
		return
	for chunk: Chunk in _chunks.values():
		if chunk.biome_generation != _biome_generation(Vector2(chunk.key) * CHUNK_M, CHUNK_M):
			chunk.level = -1
			# The new biome is already on the terrain. Retaining its old
			# exclusion overrides the shared cover one square at a time.
			var origin := Vector2(chunk.key) * CHUNK_M
			if not chunk.stale_cover and _sim.get_biome_generation(origin, CHUNK_M) != chunk.soil_generation:
				chunk.stale_cover = true
				chunk.retiring_duff = chunk.duff
				chunk.soil_step = 0
				_mask_dirty = true
	for job in _jobs:
		if job.biome_generation != _biome_generation(job.origin, FAR_CHUNK_M if job.far else CHUNK_M):
			job.stale = true
		elif job.far and job.revision == was:
			job.revision = _stamp
		elif job.far:
			job.stale = true
	for key: Vector2i in _far:
		var entry: Dictionary = _far[key]
		if int(entry["revision"]) == was and int(entry.get("biome", -1)) \
				== _biome_generation(Vector2(key) * FAR_CHUNK_M, FAR_CHUNK_M):
			entry["revision"] = _stamp
		elif _sim.get_biome_generation(Vector2(key) * FAR_CHUNK_M, FAR_CHUNK_M) != entry.soil_generation:
			entry["paint"] = _stamp

# The biome edits under what a chunk's build reads: the field's open share reaches furthest, from a
# texel centre up to 8 m outside the chunk by a 12 m tap and the border jitter to the 8 m texel the
# tap lands in, whose class is the biome map's bilinear primary (8 m more). O(generation blocks).
func _biome_generation(origin: Vector2, size: float) -> int:
	var pad := 8.0 + 12.0 + BORDER_JITTER_M + 8.0 + 8.0
	return int(_sim.get_biome_generation(origin - Vector2.ONE * pad, size + 2.0 * pad))

# A road, pad, field, grading or vegetation edit moves the land cover epoch (O(1) to read). Then
# each chunk compares its ground's revision with the one it was built at, and one whose ground
# changed is rebuilt in place: its old draw stays until the new one replaces it. A build under
# way restarts only if its own ground changed after it began: an edit elsewhere (a biome stroke
# regrowing trees across the map) leaves it running.
func _check_ground() -> void:
	var epoch := int(_sim.get_land_cover_epoch())
	if epoch == _land_cover_epoch:
		return
	_land_cover_epoch = epoch
	for job in _jobs:
		if job.ground_revision != _ground_revision(job.origin, FAR_CHUNK_M if job.far else CHUNK_M,
				job.wet):
			job.stale = true
	for chunk: Chunk in _chunks.values():
		if chunk.ground_revision != _ground_revision(Vector2(chunk.key) * CHUNK_M, CHUNK_M, chunk.wet):
			chunk.level = -1
	for key: Vector2i in _far:
		var entry: Dictionary = _far[key]
		if int(entry.get("ground", 0)) != _ground_revision(Vector2(key) * FAR_CHUNK_M, FAR_CHUNK_M,
				entry.get("wet", false)):
			entry["revision"] = -1

# The floor revision of a chunk's square, padded by the reach of the stand ramp (a crown edit
# next door changes the stand inside) and the biome jitter; for a chunk with water (`wet`), by
# the water plant field's reach, as a water edit up to that far moves its beds.
func _ground_revision(origin: Vector2, size: float, wet := false) -> int:
	var pad := FIELD_REACH_M if wet else BORDER_JITTER_M + 24.0
	return int(_sim.get_floor_revision(origin - Vector2.ONE * pad, size + 2.0 * pad))

func _show_near(shown: bool) -> void:
	if shown == _near_shown:
		return
	_near_shown = shown
	for chunk: Chunk in _chunks.values():
		if chunk.node != null:
			chunk.node.visible = shown
		if chunk.outgoing != null:
			chunk.outgoing.visible = shown
	_mask_dirty = true

func _drop(key: Vector2i) -> void:
	var chunk: Chunk = _chunks[key]
	if chunk.node != null:
		chunk.node.queue_free()
	if chunk.outgoing != null:
		chunk.outgoing.queue_free()
	_chunks.erase(key)
	_refresh_parent(key)
	_mask_dirty = true

## The loose stones a car's circle with its middle at `at` can touch: x, y, z and radius each.
## O(1) lookups; a stone near a chunk's edge is held by its own chunk.
func solid_stones_at(at: Vector2) -> Array:
	var square := Vector2i((at / SOLID_CELL_M).floor())
	var found := []
	var from := Vector2i(((at - Vector2.ONE * SOLID_CELL_M) / CHUNK_M).floor())
	var to := Vector2i(((at + Vector2.ONE * SOLID_CELL_M) / CHUNK_M).floor())
	for x in range(from.x, to.x + 1):
		for z in range(from.y, to.y + 1):
			var chunk: Chunk = _chunks.get(Vector2i(x, z))
			if chunk != null and chunk.solid.has(square):
				found.append_array(Array(chunk.solid[square]))
	return found

# The camera distance past which a level keeps none of its plants (floor_fade.gdshaderinc): the
# full model's switch, and a reduced model's impostor switch; 0 for the levels that last to the
# ring's end.
func _level_end_m(key: String) -> float:
	if not key.ends_with("_lod1"):
		return _switch_m(key)
	return _impostor_switch_m(key) if _impostor_layers.has(key.trim_suffix("_lod1")) else 0.0

# The chunk's impostors: one MultiMesh over every model, the array layer in its custom data.
func _impostor_draw(count: int, buffer: PackedFloat32Array, material: ShaderMaterial = null,
		quad: QuadMesh = null) -> MultiMeshInstance3D:
	var mm := MultiMesh.new()
	mm.transform_format = MultiMesh.TRANSFORM_3D
	mm.use_custom_data = true
	mm.mesh = quad if quad != null else _impostor_quad
	mm.instance_count = count
	mm.buffer = buffer
	var draw := MultiMeshInstance3D.new()
	draw.multimesh = mm
	draw.material_override = material if material != null else _impostor_material
	draw.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	return draw


func _finish(job: Job, laid: Dictionary) -> void:
	var key := job.key
	var node := Node3D.new()
	node.name = "Chunk_%d_%d" % [key.x, key.y]
	var count := 0
	var ranged: Array[RangedDraw] = []
	var level := job.level
	var nearest: float = 0.0 if level == 0 else BANDS_M[level - 1]
	for group: Dictionary in laid["groups"]:
		count += int(group["count"])
		var number: int = group["draw"]
		if number < 0:
			var cards := _impostor_draw(group["count"], group["buffer"],
				_water_impostor_material if number == WATER_CARDS else null)
			_stand_on(cards, job)
			if nearest >= IMPOSTOR_SWITCH_M:
				cards.set_instance_shader_parameter(&"floor_hold", true)
			node.add_child(cards)
			continue
		var reduced := number % 2 == 1
		var name := _models[number / 2] + ("_lod1" if reduced else "")
		var mm := MultiMesh.new()
		mm.transform_format = MultiMesh.TRANSFORM_3D
		mm.use_colors = true
		mm.mesh = _mesh(name)
		mm.instance_count = group["count"]
		mm.custom_aabb = group["bounds"]
		mm.buffer = group["buffer"]
		var draw := RangedDraw.new()
		draw.multimesh = mm
		_stand_on(draw, job)
		# A tile's draw of a level that ends hides once every plant in it lies past the end. The
		# visibility range measures to the draw's bounds centre, so the end reaches out by the
		# plant farthest from it: the cut then removes only plants the fade has already taken.
		if reduced and nearest >= _switch_m(name):
			draw.set_instance_shader_parameter(&"floor_hold", true)
		if group.has("roots"):
			var end_m := _level_end_m(name)
			draw.roots = group["roots"]
			draw.end_squared = end_m * end_m
			ranged.append(draw)
			draw.visibility_range_end = end_m + float(group["radius"])
		var sway := _sway_height(name)
		if sway > 0.0:
			draw.set_instance_shader_parameter(&"floor_sway_height_m", sway)
		var form := name.get_slice("_", 0)
		if OPEN_FORMS.has(form):
			draw.set_instance_shader_parameter(&"floor_open_sky", true)
		draw.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_ON \
			if not reduced and (SHADOW_FORMS.has(form) or WATER_SHADOW_FORMS.has(form)) \
			else GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		node.add_child(draw)
	var duff := _add_duff(laid["duff"], node)
	if duff != null:
		_stand_on(duff, job)
	var chunk: Chunk = _chunks.get(key)
	if chunk == null:
		chunk = Chunk.new()
		chunk.key = key
		_chunks[key] = chunk
	chunk.previous_land = chunk.individuals
	chunk.previous_water = chunk.node != null
	# A closer band already includes both representations. Limit how
	# much of the new one can take over, without submitting the old mesh too.
	chunk.detail_from = 0.0
	if chunk.level < 0 or chunk.individuals != (nearest < PATCH_SWITCH_M):
		chunk.outgoing = chunk.node
		# The retiring draw leaves the culling list. The shader keeps its
		# exact cut even if the camera moves during those three frames.
		for draw: RangedDraw in chunk.ranged:
			draw.visible = true
		chunk.progress = 1
		_fade_pair(node, chunk.outgoing, 1)
		if chunk.retiring_duff != null:
			_set_soil_cut(chunk)
	elif chunk.node != null:
		if level < chunk.level:
			chunk.detail_from = BANDS_M[chunk.level - 1]
			chunk.progress = 1
			_fade_detail(node, chunk)
		chunk.node.queue_free()
	_range_eye = Vector3.INF
	chunk.ranged = ranged
	chunk.duff = duff
	chunk.node = node
	chunk.level = level
	chunk.individuals = nearest < PATCH_SWITCH_M
	_refresh_parent(key)
	var side := int(CHUNK_M) + 1
	chunk.previous_cover = chunk.cover if chunk.outgoing != null and not chunk.stale_cover else null
	chunk.stale_cover = false
	chunk.cover = Image.create_from_data(side, side, false, Image.FORMAT_R8, laid["mask"])
	chunk.ground_revision = job.ground_revision
	chunk.wet = job.wet
	chunk.solid = laid["solid"]
	chunk.biome_generation = job.biome_generation
	chunk.soil_generation = _sim.get_biome_generation(job.origin, CHUNK_M)
	node.visible = _near_shown
	add_child(node)
	if _debug:
		print("UNDERSTORY frame %d chunk %s level %d: %d plants" % [Engine.get_process_frames(), key,
			level, count])
	chunks_built += 1
	instances_drawn = count
	_mask_dirty = true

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
			else "litter" if LITTER_FORMS.has(form) else "fade")
	# The floor's own materials, one per form (or opaque kind) and level: no other drawing shares
	# them, and the models sharing one share their switch. A full model ends over its switch band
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
		# A reduced model with an impostor ends where the impostor takes over.
		var base := name.trim_suffix("_lod1")
		var end := _impostor_switch_m(base)
		material.set_shader_parameter("floor_fade_m", Vector2(end - SWITCH_BAND_M, end) \
			if _impostor_layers.has(base) else FLOOR_FADE_M)
	_meshes[name] = mesh
	return mesh

# A mesh's height in its model's metres when its form sways (SWAY_FORMS), else 0: the floor's
# opaque material bends it by its share of this (floor_sway_height_m). Once per mesh.
func _sway_height(mesh_name: String) -> float:
	if not _sway_heights.has(mesh_name):
		var base := mesh_name.trim_suffix("_lod1")
		_sway_heights[mesh_name] = _mesh(mesh_name).get_aabb().end.y \
			if SWAY_FORMS.has(base.substr(0, base.rfind("_"))) else 0.0
	return _sway_heights[mesh_name]

# The duff under the floor: GROUND_STEP_M cells over the cover lattice, the colour of the set at
# each vertex, dithered out with the cover so its edge frays like the plants'.
func _add_duff(arrays: Array, node: Node3D) -> MeshInstance3D:
	if arrays.is_empty():
		return null
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	var draw := MeshInstance3D.new()
	draw.mesh = mesh
	draw.material_override = _duff_material()
	draw.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	node.add_child(draw)
	return draw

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

# The far chunks out to PATCH_END_M: wanted, dropped and built after the near ones, with what
# is left of the frame's budget.
# The far chunks the camera wants, each with its nearest distance; drops the others.
func _far_wanted(eye: Vector2, height: float) -> Dictionary:
	_paint_pending = false
	var wanted := {}
	if height - _ceiling < PATCH_END_M.y and not _patch_sets.is_empty():
		var reach := ceili(PATCH_END_M.y / FAR_CHUNK_M)
		var at := Vector2i(floori(eye.x / FAR_CHUNK_M), floori(eye.y / FAR_CHUNK_M))
		for dz in range(-reach, reach + 1):
			for dx in range(-reach, reach + 1):
				var key := at + Vector2i(dx, dz)
				var d := _chunk_distance(key, eye, height, FAR_CHUNK_M)
				if d < PATCH_END_M.y:
					wanted[key] = d
					if d < REDUCED_M and _far.has(key) and _far[key].get("paint") == _stamp:
						_paint_pending = true
	var shown := not wanted.is_empty()
	if shown != _far_shown:
		_far_shown = shown
		for entry: Dictionary in _far.values():
			var far_node: Node3D = entry["node"]
			if far_node != null:
				far_node.visible = shown and entry.progress > 0
			if entry.outgoing != null:
				entry.outgoing.visible = shown
	if not shown:
		return wanted
	for key: Vector2i in _far.keys():
		if not wanted.has(key):
			var node: Node = _far[key]["node"]
			if node != null:
				node.queue_free()
			if _far[key].outgoing != null:
				_far[key].outgoing.queue_free()
			_far.erase(key)
	for job in _jobs:
		if job.far and not wanted.has(job.key):
			job.stale = true
	return wanted

# The nearest wanted far chunk not built for the current biome map, or an unwanted key.
func _next_far(wanted: Dictionary) -> Vector2i:
	var best := Vector2i(NO_CHUNK, 0)
	var best_d := INF
	for key: Vector2i in wanted:
		if _far.has(key) and (_far[key].revision == _stamp or _far[key].get("progress", FADE_STEPS) < FADE_STEPS):
			continue
		if not _far.has(key) and _leaves(key, FAR_CHUNK_M, PATCH_END_M.y):
			continue
		if _under_way(key, true) or _held_under(Vector2(key) * FAR_CHUNK_M, FAR_CHUNK_M):
			continue
		var d := float(wanted[key])
		if _far.has(key):
			if d < REDUCED_M and _far[key].get("paint") == _stamp:
				d -= REDUCED_M
			d -= PATCH_END_M.y
		if d < best_d:
			best_d = d
			best = key
	return best

func _finish_far(job: Job, laid: Dictionary, distance_m: float) -> void:
	var key := job.key
	var old: Node3D = _far[key].node if _far.has(key) else null
	var node: MultiMeshInstance3D = null
	var land_buffer: PackedFloat32Array = laid["land"]
	if not land_buffer.is_empty():
		# The chunk's own material: the patch material with its cover lattice.
		var material := _patch_material.duplicate() as ShaderMaterial
		var n := int(FAR_CHUNK_M / FAR_STEP_M) + 1
		material.set_shader_parameter("patch_cover", ImageTexture.create_from_image(
			Image.create_from_data(n, n, false, Image.FORMAT_RG8, laid["cover"])))
		material.set_shader_parameter("patch_cover_bounds", Vector4(job.origin.x - 0.5 * FAR_STEP_M,
			job.origin.y - 0.5 * FAR_STEP_M, n * FAR_STEP_M, n * FAR_STEP_M))
		node = _impostor_draw(land_buffer.size() / 16, land_buffer, material, _patch_quad)
		_stand_on(node, job)
	var land := node
	var water_draw: MultiMeshInstance3D
	var water_buffer: PackedFloat32Array = laid["water"]
	if not water_buffer.is_empty():
		var water := _impostor_draw(water_buffer.size() / 16, water_buffer, _far_water_material)
		water_draw = water
		_stand_on(water, job)
		if node == null:
			node = water
		else:
			node.add_child(water)
	# At most 3 x 3 parent squares intersect the close ring. Keep their
	# previous cards visible until the last painted one has a replacement.
	var stage: bool = distance_m < REDUCED_M and _far.has(key) and _far[key].get("paint") == _stamp
	if node != null:
		node.visible = _far_shown and not stage
		node.name = "Far_%d_%d" % [key.x, key.y]
		add_child(node)
	if not stage:
		_fade_pair(node, old, 1)
	_far[key] = {"progress": 0 if stage else 1, "outgoing": old, "land": land, "water": water_draw, "node": node, "revision": job.revision, "ground": job.ground_revision,
		"soil_generation": _sim.get_biome_generation(job.origin, FAR_CHUNK_M),
		"wet": job.wet, "biome": job.biome_generation}
	_publish_children(key)
	if _debug:
		print("UNDERSTORY frame %d far %s water %d" % [Engine.get_process_frames(), key,
			water_buffer.size() / 16])

static func _hash(x: int, z: int) -> int:
	var h := (x * 73856093) ^ (z * 19349663)
	h = (h ^ (h >> 13)) * 1274126177
	return absi(h ^ (h >> 16))

# The cover of the built chunks as one R8 texture around the camera, for the grass to thin under.
func _update_mask(eye: Vector2) -> void:
	var reach := ceili(REDUCED_M / CHUNK_M) + 1
	var origin := (Vector2(floori(eye.x / CHUNK_M), floori(eye.y / CHUNK_M)) - Vector2.ONE * reach) * CHUNK_M
	if origin != _mask_origin:
		_mask_origin = origin
		_mask_dirty = true
	# A mask without a chunk thins nothing wherever it lies: one such upload serves until a chunk
	# is back, not one a frame of a sweep, with a new uniform set for each grass draw.
	var is_blank := _chunks.is_empty() or not _near_shown
	if not _mask_dirty or (is_blank and _mask_blank):
		return
	_mask_dirty = false
	_mask_blank = is_blank
	var size := int((2 * reach + 1) * CHUNK_M / MASK_TEXEL_M)
	if _mask_image == null:
		_mask_image = Image.create(size, size, false, Image.FORMAT_R8)
	var image := _mask_image
	image.fill(Color.BLACK)
	var per := int(CHUNK_M / MASK_TEXEL_M)
	# Hidden chunks thin no grass.
	for key: Vector2i in _chunks:
		if not _near_shown:
			break
		var chunk: Chunk = _chunks[key]
		if chunk.stale_cover or chunk.cover.get_width() < per:
			continue
		var base := Vector2i(((Vector2(key) * CHUNK_M - origin) / MASK_TEXEL_M).round())
		var rect := Rect2i(0, 0, per, per)
		if chunk.progress < FADE_STEPS and chunk.detail_from == 0.0:
			if chunk.previous_cover != null:
				image.blit_rect(chunk.previous_cover, rect, base)
			image.blit_rect_mask(chunk.cover, _mask_steps[chunk.progress - 1], rect, base)
		else:
			image.blit_rect(chunk.cover, rect, base)
	if _mask_texture == null or _mask_texture.get_size() != Vector2(size, size):
		_mask_texture = ImageTexture.create_from_image(image)
	else:
		_mask_texture.update(image)
	# Texel i holds lattice point origin + i * MASK_TEXEL_M: the texture's texel centres sit on
	# the lattice when its bounds start half a texel before the origin.
	var corner := origin - Vector2.ONE * (0.5 * MASK_TEXEL_M)
	var bounds := Vector4(corner.x, corner.y, size * MASK_TEXEL_M, size * MASK_TEXEL_M)
	var grass: Node = get_parent().get_node_or_null("Grass")
	if grass == null:
		return
	for i in grass.get_child_count():
		var draw := grass.get_child(i) as MultiMeshInstance3D
		if draw == null:
			continue
		var material := draw.material_override as ShaderMaterial
		if material != null:
			material.set_shader_parameter("understory_mask", _mask_texture)
			material.set_shader_parameter("understory_world_bounds", bounds)
			material.set_shader_parameter("understory_fade_m", FLOOR_FADE_M)

# Each 96 m draw covers 4 x 4 near chunks. Refresh as a child fades.
# Water individuals survive even in a chunk built without land individuals.
func _refresh_parent(key: Vector2i) -> void:
	var parent := Vector2i((Vector2(key) * (CHUNK_M / FAR_CHUNK_M)).floor())
	if _far.has(parent):
		_publish_children(parent)

# A signed cut selects complementary subsets of the old and new draws.
func _fade_draws(node: Node3D, cut: float) -> void:
	if node == null:
		return
	if node is GeometryInstance3D:
		node.set_instance_shader_parameter(&"floor_cut", cut)
	for i in node.get_child_count():
		node.get_child(i).set_instance_shader_parameter(&"floor_cut", cut)

func _fade_pair(node: Node3D, old: Node3D, step: int) -> void:
	var cut := float(step) / FADE_STEPS
	_fade_draws(node, cut)
	if old != null:
		if step == FADE_STEPS:
			old.queue_free()
		else:
			_fade_draws(old, -cut)

func _fade_detail(node: Node3D, chunk: Chunk) -> void:
	var limit := Vector2(chunk.detail_from, float(chunk.progress) / FADE_STEPS)
	for i in node.get_child_count():
		var draw := node.get_child(i) as MultiMeshInstance3D
		if draw != null:
			draw.set_instance_shader_parameter(&"floor_detail", limit)

func _set_soil_cut(chunk: Chunk) -> void:
	chunk.retiring_duff.set_instance_shader_parameter(&"floor_cut", -float(chunk.soil_step) / FADE_STEPS)

func _advance_fades() -> bool:
	var is_fading := false
	for key: Vector2i in _chunks:
		var chunk: Chunk = _chunks[key]
		if chunk.progress < FADE_STEPS:
			is_fading = true
			chunk.progress += 1
			if chunk.detail_from > 0.0:
				_fade_detail(chunk.node, chunk)
			else:
				_fade_pair(chunk.node, chunk.outgoing, chunk.progress)
				if chunk.progress == FADE_STEPS:
					chunk.outgoing = null
					chunk.previous_cover = null
				_mask_dirty = true
				_refresh_parent(key)
		# Terrain already has the painted soil. Uncover it on one clock
		# across the stroke while the old plants wait for replacements.
		if chunk.retiring_duff != null:
			is_fading = true
			chunk.soil_step += 1
			if chunk.soil_step >= FADE_STEPS:
				chunk.retiring_duff.visible = false
				chunk.retiring_duff = null
			else:
				_set_soil_cut(chunk)
	for key: Vector2i in _far:
		var entry: Dictionary = _far[key]
		is_fading = is_fading or entry.progress < FADE_STEPS
		if entry.progress == 0:
			# A newer edit must never wait for its own superseded draw.
			if _paint_pending and entry.revision == _stamp:
				continue
			if entry.node != null:
				entry.node.visible = _far_shown
		if entry.progress < FADE_STEPS:
			entry.progress += 1
			_fade_pair(entry.node, entry.outgoing, entry.progress)
			if entry.progress == FADE_STEPS:
				entry.outgoing = null
	return is_fading

func _child_progress(parent: Vector2i, water: bool) -> Vector4:
	var rows := Vector4.ZERO
	for i in 16:
		var chunk: Chunk = _chunks.get(parent * 4 + Vector2i(i % 4, i / 4))
		if chunk == null:
			continue
		var before := chunk.previous_water if water else chunk.previous_land
		var after := water or chunk.individuals
		var value := 0
		if after:
			value = FADE_STEPS if before else chunk.progress
		elif before and chunk.progress < FADE_STEPS:
			value = 8 | chunk.progress
		rows[i / 4] += value << (4 * (i % 4))
	return rows

func _publish_children(parent: Vector2i) -> void:
	var entry: Dictionary = _far[parent]
	var origin := Vector2(parent) * FAR_CHUNK_M
	for channel in 2:
		var draw: MultiMeshInstance3D = entry["land" if channel == 0 else "water"]
		if draw != null:
			draw.set_instance_shader_parameter(&"floor_children", Vector3(origin.x, origin.y, CHUNK_M))
			draw.set_instance_shader_parameter(&"floor_rows", _child_progress(parent, channel == 1))
