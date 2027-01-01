# SPDX-License-Identifier: GPL-3.0-or-later

## The forest floor around the camera: seamless 12 m tiles of 3D ground cover
## (tools/understory_tiles.py, one file per floor set in the vegetation pack's understory/tiles)
## stamped over CHUNK_M chunks wherever the biome map has forest floor and trees stand.
##
## Each chunk asks once for what it reads of the world, which the simulation reads in the background
## (request_floor_reading): its ground (heights and where wild cover may grow, off roads, paving,
## pads, fields and water), the biome grid (native samples) and the forest floor field (the stand's
## crowns and the open-canopy share, the terrain's own). A plant stands where its own set is the biome's
## (sampled with a jitter of a few metres, so set borders interleave instead of following the
## texels), the ground is open and the stand is closed enough (a ramp, so the floor frays into
## meadow). Each 12 m cell picks a tile variant, a quarter turn and a mirror from a hash.
## The water's plants (WATER_FORMS) stand on a lattice of their own over the water plant field's
## beds (the reading's `plants`), the same plants at every level (_bed_plant).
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
## instead (_far_water_row), and past them the water takes the beds' colour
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
# The water's plants: each BED_STEP_M lattice point, moved up to BED_JITTER of a step by its hash,
# holds one reed, lily, club-rush or sedge plant or none, chosen by _bed_kind from the field's densities
# and the stand noise. The near chunks (_stamp_bed), the far ones (_far_water_row) and the water's
# own colour past them (water.gdshader water_plant_bed) all read that one rule, so a bed keeps its
# plants, its gaps and its outline from the shore to the highest view. A floating form
# (SURFACE_FORMS) stands at the water's surface, the others on its bed, or WATER_ROOT_M under the
# surface where the drawn bed lies deeper: the field's beds follow a littoral bed, gentle in
# sheltered water, while the importer's uncharted bed drops 1.5 m within 10 m of the shore and
# would drown a bed 50 m out.
const WATER_FORMS := ["lily", "reed", "clubrush", "fensedge"]
const SURFACE_FORMS := ["lily"]
# The forms drawn as open-air blades: they pass the sun, keep their painted colour and take the
# sky's ambient. The bank's plants (shore_*) answer the light as the bed's beside them do, or a
# line showed at the water.
const OPEN_FORMS := ["shore", "lily", "reed", "clubrush", "fensedge"]
const WATER_MIN_DEPTH_M := 0.05
const WATER_ROOT_M := 0.5
# The baked cover from which a water impostor's texel draws (floor_impostor.gdshaderinc alpha_cut).
const WATER_ALPHA_CUT := 0.16
const BED_STEP_M := 1.2
# About how far a clump reaches from its middle.
const BED_CLUMP_M := 0.6
const BED_JITTER := 0.4
# Per kind of _bed_kind: none, a reed clump (1.6 m across), a lily's pads (1.2 m), a club-rush
# clump (1.4 m), a sedge tussock (1.4 m).
const BED_MODELS := [[], ["reed_0", "reed_1"], ["lily_0", "lily_1", "lily_2", "lily_3"],
	["clubrush_0", "clubrush_1"], ["fensedge_0", "fensedge_1"]]
# The stand noise, metres a cell and weight: the broad one leaves channels between stands, the
# fine one ragged edges; BED_GRAIN is each plant's own share. A bed holds a plant where its
# density times its kind's BED_FILL passes them, so lilies keep to loose patches with open water
# between while a full reed bed closes up.
const BED_NOISE_M := Vector2(9.0, 3.2)
const BED_NOISE_WEIGHTS := Vector2(0.62, 0.38)
const BED_CONTRAST := 1.5
const BED_GRAIN := 0.3
const BED_FILL := Vector2(0.98, 0.56)
# Where the noise of BED_RUSH_M cells passes BED_RUSH, a lily patch is a club-rush stand instead, and
# where it is under BED_SEDGE the reed belt is a sedge fringe.
const BED_RUSH_M := 26.0
const BED_RUSH := 0.66
const BED_SEDGE := 0.42
# How far a water edit moves the field (plants.rs FETCH_REACH_M): a chunk with water keys its
# revision over this much around it.
const FIELD_REACH_M := 512.0
# A floating form's height over the water the game draws: the floor ground's water_level is the
# surface's level, and water.gdshader draws it WATER_SURFACE_LIFT_M above that (its constant of
# the name). A pad has no thickness, so at the level itself it lay under the drawn surface and the
# water drew over it near the camera. It floats FLOAT_M over the drawn surface, at every level
# (the impostor lies in the plane through it, floor_impostor.gdshaderinc), except SUNK_SHARE of
# the pads, which lie SUNK_M under it, as some leaves of a real lake do, and show through the
# water as a darker layer.
const WATER_SURFACE_LIFT_M := 0.05
const FLOAT_M := 0.025
const SUNK_SHARE := 0.06
const SUNK_M := 0.04
# Forms that bend in the wind as the grass does (vegetation_wind.gdshaderinc floor_wind_bend), by
# their model name less its index: the lakeshore's upright plants. The heath's dwarf shrubs are
# stiff woody mats a hand high, which a grass's bend would move by under a centimetre; the
# forest floor's bilberry and fern sway already through their card material
# (TreeSpecies.SHRUB_SWAY_PER_M). Lilies float and move only under a helicopter (rotor_wind_float).
const SWAY_FORMS := ["shore_reed", "shore_sedge", "shore_meadowsweet", "shore_gale",
	"shore_willow", "shore_green", "shore_loosestrife", "reed", "clubrush", "fensedge"]
# The span, either side, over which a lying form reads the ground's slope.
const TILT_REACH_M := 1.5
# The lakeshore's characters (_tile_index), the metres over which they change, and the noise values
# that part them into about 40, 35 and 25 % of the shore.
const SHORE_KINDS := 3
const SHORE_KIND_M := 42.0
const SHORE_KIND_CUTS := Vector2(0.45, 0.66)
# The bank's edge (_shore_share), from the biome grid's shore weight: 1 on water and lakeshore
# texels, falling to 0 over the 8 m to a meadow's. The weight is moved by the wander at two scales,
# SHORE_STRETCH times longer for thick, thin and open stretches and as it is for the outline, then
# ramped. understory_share.gdshaderinc holds the same numbers.
const SHORE_STRETCH := 5.0
const SHORE_WANDER := Vector2(0.24, 0.09)
const SHORE_RAMP := Vector2(0.20, 0.56)
# Bank plants root in the soil cells against a stone where the shore weight reaches this within
# SHORE_STONE_REACH_M, at this share.
const SHORE_STONE_WEIGHT := 0.06
const SHORE_STONE_REACH_M := 5.0
const SHORE_STONE_SHARE := 0.85
# Floor weights and the class-to-set mapping live in biome_api/floor.rs.
const SET_NAMES := ["mesic", "dry_heath", "rocky", "spruce_mire", "pine_mire", "herb_rich", "lakeshore"]
# A whole number of the 12 m tiles. Small, so the full models' share of a chunk that straddles
# the small switch stays small.
const CHUNK_M := 24.0
# Stones a car cannot drive over (solid_stones_at): from this height, a little inside their outline,
# looked up by squares this size for a car this far to each side.
const SOLID_HEIGHT_M := 0.4
const SOLID_SHARE := 0.85
const SOLID_CELL_M := 4.0
const SOLID_REACH_M := 1.6
const GROUND_STEP_M := 1.0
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
const IMPOSTOR_KEY := "@impostor"
# A water form's impostor past the patch switch: no patch carries the water's plants (the patch
# bake lays a set's land plants), so a lily or reed keeps its impostor to the ring's end, drawn
# with a material that fades at FLOOR_FADE_M instead of at the patch switch.
const WATER_IMPOSTOR_KEY := "@water_impostor"
const IMPOSTOR_FILE := "impostors/floor_impostors.json"
# Past this a plant gives way to its patch (rocks and logs excepted), handing over by distance
# over the last PATCH_BAND_M before it.
const PATCH_SWITCH_M := 40.0
const PATCH_BAND_M := 8.0
# A patch: a PATCH_M square of a tile's plants. PATCHES_PER_SET squares of each set, at
# PATCH_SQUARES of the tile's 4 x 4 (row-major from the tile's -x, -z corner), from its tiles in
# turn: spread over the tiles so the patches differ.
const PATCH_M := 3.0
# Patches stand PATCH_STEP_M apart, each moved up to PATCH_JITTER of that from its cell's centre
# and turned by any angle, so the rounded squares the shader keeps of them overlap without a
# lattice. On a PATCH_M grid at quarter turns the squares met edge to edge, and the six squares
# of a set repeated as a visible grid. A whole number of steps a FAR_CHUNK_M.
const PATCH_STEP_M := 2.0
const PATCH_JITTER := 0.3
# The most slope length one patch covers in its cell, and the most patches a cell lays (a grade
# of about 2.7 needs three): see _place_patch.
const PATCH_SLOPE_SHARE_M := 2.5
const PATCH_SLOPE_MOST := 3
const PATCHES_PER_SET := 6
const PATCH_SQUARES := [5, 10, 3, 12, 6, 9]
# Groups (VEG-56): where the floor is the GROUP_SET alone, the patch level draws the tile's own
# plants instead of a scattered patch: each GROUP_M square of the tile stamped there, baked as one
# impostor and stood at the same place, turn and mirror (_place_group), so the handover swaps a
# square's plants for a picture of the same plants. Decided per GROUP_BLOCK_M block, a whole number
# of group and patch cells (_grouped); mixed blocks keep the patches.
const TILE_M := 12.0
const GROUP_M := 3.0
const GROUP_BLOCK_M := 6.0
const GROUP_SET := "mesic"
const GROUP_FILE := "impostors/floor_groups.json"
# A group's edge seed (INSTANCE_CUSTOM.w; a patch's lies under 1): no rounded or ragged rim.
const GROUP_SEED := 2.0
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
# Chunks laid out at once on worker threads (_lay, _lay_far); an edited chunk may start one more.
const BUILD_JOBS := 3
# Chunks asked for beyond those: their readings come in while the workers lay out the others.
const READ_AHEAD := 2
# What a chunk's biome grid holds past its square: the border jitter's reach and a texel.
const BLEND_PAD_M := BORDER_JITTER_M + 8.0
# The crown cover's ramp, 0 to 1 of the 40 m average, over which the floor fades in.
const STAND_RAMP := Vector2(0.015, 0.07)
# The ramp's wander (understory_share.gdshaderinc UNDERSTORY_WANDER_M and UNDERSTORY_WANDER).
const WANDER_M := 4.5
const WANDER := 0.018
# How far the bedrock share wanders at half exposure (understory_share.gdshaderinc
# UNDERSTORY_ROCK_WANDER).
const ROCK_WANDER := 0.16
const MASK_32 := 0xffffffff
# Bytes a texel of the floor field (take_floor_reading): R crowns, G stand, B open, A the
# exposed bedrock.
const FIELD_CHANNELS := 4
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

# A chunk being built. The simulation reads the world for it in the background (_ask), the main
# thread takes the reading into `build` (_begin, _begin_far), a worker lays the plants out and packs
# the draws' arrays (_lay, _lay_far), and the main thread publishes them (_finish, _finish_far). `build` is the worker's alone until its task is done: what
# the main thread asks of a running job is held here.
class Job:
	var build := {}
	var far := false
	## Renews a chunk whose world was edited: it goes ahead of the others (_ask).
	var edit := false
	## The reading asked for (request_floor_reading), 0 once it is taken; then the worker's task.
	var reading := 0
	var task := -1
	## Its ground, biome or need changed: its result is thrown away.
	var stale := false
	var key: Vector2i
	var origin: Vector2
	var level := 0
	var wet := false
	## The revisions when the reading was asked for, which is never older than they are:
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
# Per model index, 1 for a form that lies along the ground (LIES_FLAT) rather than stands up.
var _lies_flat := PackedByteArray()
# Loose stones share the tile's placement seed but can sit on exposed rock.
var _loose_stone := PackedByteArray()
# Per model index: 0 for a land form, 1 for a water form on the bed, 2 for one at the surface.
var _water_form := PackedByteArray()
# Per mesh name, its height when it sways (SWAY_FORMS), else 0 (_sway_height); per model index,
# its reduced model's, which its impostor bends by, or -1 until asked (_impostor_sway).
var _sway_heights := {}
var _impostor_sways := PackedFloat32Array()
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
# Per band, per model index, its level keys (_band_keys).
var _keys_by_band: Array = []
var _meshes := {}
var _chunks := {}
# The jobs under way, in the order they began, which is the order they publish in.
var _jobs: Array[Job] = []
# Mesh bounds by mesh name, for the workers: read-only once _ready has filled it.
var _bounds := {}
var _sim: Node
var _terrain: Node
# Kept across the menu and world scenes so the duff retains its compiled pipelines.
static var _duff_surface: ShaderMaterial
## Impostor array layer per floor model; empty when the pack has no floor bake.
var _impostor_layers := {}
var _impostor_material: ShaderMaterial
var _water_impostor_material: ShaderMaterial
# The far chunks' water impostors (_far_water_row): fading in over FLOOR_FADE_M.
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
var read_us := 0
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
		for name: String in [model, model + "_lod1"]:
			_bounds[name] = _mesh(name).get_aabb()
	if not _models.is_empty():
		_duff_material()
	# The caches a build reads, filled here so no worker writes them.
	for band in BANDS_M.size() + 1:
		_band_keys(band)
	for index in _models.size():
		if _impostor_layers.has(_models[index]):
			_impostor_sway(index)
	mesh_warm_us = Time.get_ticks_usec() - started

func _exit_tree() -> void:
	for job in _jobs:
		if job.task != -1:
			WorkerThreadPool.wait_for_task_completion(job.task)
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
			# The bed lattice places the water's plants (_stamp_bed).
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
		_lies_flat.append(int(LIES_FLAT.has(name.get_slice("_", 0))))
		_water_form.append(_water_kind(name))
		_loose_stone.append(int(name.get_slice("_", 0) == "rock"))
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

# Publishes the chunks laid out since the last frame, hands the readings that came in to the workers
# and asks for the ones the camera wants next. O(chunks in reach), and O(1) while the camera stands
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
	var has_published := false
	# Publish what is laid out, in the order it began: the far chunk under a near one lands first.
	while not _jobs.is_empty() and _jobs[0].task != -1 \
			and WorkerThreadPool.is_task_completed(_jobs[0].task) \
			and Time.get_ticks_usec() - started < _frame_budget_us:
		var job: Job = _jobs.pop_front()
		has_published = true
		WorkerThreadPool.wait_for_task_completion(job.task)
		if job.stale:
			continue
		var publishing := Time.get_ticks_usec()
		if job.far:
			job.build["revision"] = job.revision
			_finish_far(job.build, far_wanted.get(job.key, INF))
		else:
			_finish(job.build)
		publish_us += Time.get_ticks_usec() - publishing
	var is_next_known := not has_published
	while Time.get_ticks_usec() - started < _frame_budget_us:
		if not is_next_known:
			next = _next_chunk(wanted, eye, height)
			far_next = _next_far(far_wanted)
		is_next_known = false
		near_edit = _chunks.has(next) and _chunks[next].level < 0
		far_edit = _far.has(far_next)
		if _jobs.size() >= BUILD_JOBS + READ_AHEAD + int(near_edit or far_edit):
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
		var reading := Time.get_ticks_usec()
		if (near_edit and not far_edit) or (near_edit == far_edit and near_d <= far_d \
				and not (painted and near_d >= PATCH_SWITCH_M)):
			_ask(next, wanted[next], false, near_edit)
		else:
			_ask(far_next, 0, true, far_edit)
		read_us += Time.get_ticks_usec() - reading
	_take_readings(BUILD_JOBS, started)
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
		and step == Vector3.ZERO and not is_fading and not has_published and not _strokes_pending
	_rest_view = view if is_done else []

# Asks for a chunk's reading and notes the revisions it will be at least as new as. An `edit` goes
# ahead of every chunk not being laid out yet. O(_jobs).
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
	job.reading = _sim.request_floor_reading(job.origin, size, FAR_STEP_M if far else GROUND_STEP_M,
		BLEND_PAD_M)
	var at := _jobs.size()
	while edit and at > 0 and _jobs[at - 1].task == -1 and not _jobs[at - 1].edit:
		at -= 1
	_jobs.insert(at, job)

# Hands the readings that came in to the workers while fewer than `most` chunks are being laid out (an
# edit may be one more) and the frame's budget lasts. One whose world changed since it was asked for
# goes, and its chunk is asked for again. The first that has not come in holds those after it: chunks
# are published in the order of _jobs, so one laid out ahead of it would keep a worker's place, and
# enough of them would leave none for it. O(_jobs).
func _take_readings(most: int, started: int) -> void:
	var held := false
	var laying := 0
	for job in _jobs:
		laying += int(job.task != -1)
	var at := 0
	while at < _jobs.size():
		var job: Job = _jobs[at]
		if job.task != -1:
			at += 1
			continue
		if job.stale:
			_sim.cancel_floor_reading(job.reading)
			_jobs.remove_at(at)
			continue
		held = held or laying >= most + int(job.edit) \
			or Time.get_ticks_usec() - started >= _frame_budget_us
		if held:
			at += 1
			continue
		var reading := Time.get_ticks_usec()
		var read: Dictionary = _sim.take_floor_reading(job.reading)
		if read.is_empty():
			held = true
			at += 1
			continue
		if read.has("gone") or not _serves(job, read):
			_jobs.remove_at(at)
			continue
		job.reading = 0
		job.build = _begin_far(job, read) if job.far else _begin(job, read)
		job.task = WorkerThreadPool.add_task((_lay_far if job.far else _lay).bind(job.build), false,
			"Forest floor chunk")
		laying += 1
		at += 1
		read_us += Time.get_ticks_usec() - reading

# Whether a reading still stands, now that it shows whether its chunk is wet: a wet chunk's ground
# reaches farther than _check_ground has looked, and a terrain stroke begun or released since would
# be half in it.
func _serves(job: Job, read: Dictionary) -> bool:
	var size := FAR_CHUNK_M if job.far else CHUNK_M
	job.wet = read["biome"].get("wet", false)
	if job.wet:
		job.ground_revision = job.wet_revision
		if job.wet_revision != _ground_revision(job.origin, size, true):
			return false
	return not _held_under(job.origin, size) \
		and (_terrain == null or job.strokes == _terrain.released_strokes())

# Throws away every build under way. The tasks run out; _stream collects them and the readings.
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

# The levels a plant draws in a chunk of `band`: the full model while the chunk's nearest point
# lies inside its switch, the reduced one unless its impostor has taken over, and its impostor if
# it has one.
# _level_keys per model index for one band, built once: the stamp asks for every placement.
func _band_keys(band: int) -> Array:
	while _keys_by_band.size() <= band:
		_keys_by_band.append([])
	var keys: Array = _keys_by_band[band]
	if keys.size() != _models.size():
		keys.clear()
		for name in _models:
			keys.append(_level_keys(name, band))
	return keys

func _level_keys(name: String, band: int) -> Array:
	var keys := []
	var nearest: float = 0.0 if band == 0 else BANDS_M[band - 1]
	var form := name.get_slice("_", 0)
	var patched := not _patch_sets.is_empty()
	var water_kept := patched and WATER_FORMS.has(form) and _impostor_layers.has(name)
	if nearest >= PATCH_SWITCH_M and patched and not SHADOW_FORMS.has(form) and not water_kept:
		return keys
	if nearest < _switch_m(name):
		keys.append(name)
	var impostor := _impostor_layers.has(name)
	if not impostor or nearest < _impostor_switch_m(name):
		keys.append(name + "_lod1")
	if impostor:
		keys.append(WATER_IMPOSTOR_KEY if water_kept else IMPOSTOR_KEY)
	return keys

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
static func _stand_on(draw: GeometryInstance3D, build: Dictionary) -> void:
	draw.set_instance_shader_parameter(&"floor_strokes", build["strokes"])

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

# The chunk's build from its reading and the terrain as it is drawn; _lay does the rest.
func _begin(job: Job, read: Dictionary) -> Dictionary:
	var ground: Dictionary = read["ground"]
	_read_drawn(ground, job.origin)
	var build := {"key": job.key, "level": job.level, "origin": job.origin, "ground": ground,
		"biome": read["biome"], "field": read["field"], "n": int(ground["n"]), "transforms": {},
		IMPOSTOR_KEY: [], WATER_IMPOSTOR_KEY: [], "stones": [], "packed": {}, "wet": job.wet,
		"ground_revision": job.ground_revision, "biome_generation": job.biome_generation,
		"strokes": job.strokes}
	if read.has("plants"):
		build["plants"] = read["plants"]
	return build

# A chunk's plants, duff and grass mask, on a worker thread: it touches `build` and what _ready made
# and nothing else, neither the simulation nor the scene. O(n^2 + placements).
func _lay(build: Dictionary) -> void:
	var n: int = build["n"]
	var origin: Vector2 = build["origin"]
	var cover := PackedByteArray()
	cover.resize(n * n)
	if n > 0 and not (build["biome"] as Dictionary).is_empty():
		_drape(build["ground"], origin)
		# The cover lattice first: open ground and the floor's share, for the grass mask and the duff.
		var open: PackedByteArray = build["ground"]["open"]
		var margin: PackedByteArray = build["ground"]["margin"]
		for j in n:
			for i in n:
				var xz := origin + Vector2(i, j) * GROUND_STEP_M
				var c := 0.0
				if open[j * n + i] == 1:
					var weights := _floor_weights(build, xz)
					if weights.x > 0.0:
						# The bank stands in the open: no crowns gate it.
						c = weights.x * (1.0 if weights.z > 0.0 else _floor_share(build, xz))
				cover[j * n + i] = int(c * margin[j * n + i])
		build["cover"] = cover
		var per_side := int(CHUNK_M / 12.0)
		for t in per_side * per_side:
			_stamp_tile(build, Vector2i(t % per_side, t / per_side))
		for group: String in build["transforms"]:
			_pack_group(build, group)
	build["cover"] = cover
	build["duff"] = _duff_arrays(build)
	build["mask"] = _grass_mask(build)

# The draws' arrays of one group of plants: a MultiMesh's `buffer` (_buffer), its bounds as the
# renderer would find them, and for a level that ends the box and the reach of its roots. O(plants).
func _pack_group(build: Dictionary, group: String) -> void:
	var list: Array = build["transforms"][group]
	var name := group.get_slice("#", 0)
	if name == IMPOSTOR_KEY or name == WATER_IMPOSTOR_KEY:
		build["packed"][group] = {"count": list.size(), "buffer": _buffer(list, build[name])}
		return
	var packed := {"count": list.size(), "buffer": _buffer(list, [])}
	var mesh: AABB = _bounds[name]
	var bounds: AABB = (list[0] as Transform3D) * mesh
	for at: Transform3D in list:
		bounds = bounds.merge(at * mesh)
	packed["bounds"] = bounds
	if _level_end_m(name) > 0.0:
		var centre := bounds.get_center()
		var radius := 0.0
		var roots := AABB((list[0] as Transform3D).origin, Vector3.ZERO)
		for at: Transform3D in list:
			radius = maxf(radius, at.origin.distance_to(centre))
			roots = roots.expand(at.origin)
		packed["radius"] = radius
		packed["roots"] = roots
	build["packed"][group] = packed

# A MultiMesh `buffer`: per instance its transform's three rows, then its custom data from `data`
# (an array layer, or a whole datum), or white where `data` is empty. O(instances).
static func _buffer(list: Array, data: Array) -> PackedFloat32Array:
	var buffer := PackedFloat32Array()
	buffer.resize(list.size() * 16)
	var k := 0
	for i in list.size():
		var at: Transform3D = list[i]
		var b := at.basis
		buffer[k] = b.x.x
		buffer[k + 1] = b.y.x
		buffer[k + 2] = b.z.x
		buffer[k + 3] = at.origin.x
		buffer[k + 4] = b.x.y
		buffer[k + 5] = b.y.y
		buffer[k + 6] = b.z.y
		buffer[k + 7] = at.origin.y
		buffer[k + 8] = b.x.z
		buffer[k + 9] = b.y.z
		buffer[k + 10] = b.z.z
		buffer[k + 11] = at.origin.z
		var datum := Color.WHITE
		if not data.is_empty():
			datum = data[i] if data[i] is Color else Color(data[i], 0.0, 0.0, 0.0)
		buffer[k + 12] = datum.r
		buffer[k + 13] = datum.g
		buffer[k + 14] = datum.b
		buffer[k + 15] = datum.a
		k += 16
	return buffer

# The grass's exclusion from the cover and the slabs (Chunk.cover). Zero is kept for a chunk not
# built yet. O(n^2).
static func _grass_mask(build: Dictionary) -> PackedByteArray:
	var mask: PackedByteArray = (build["cover"] as PackedByteArray).duplicate()
	var open: PackedByteArray = build["ground"].get("open", PackedByteArray())
	var side: int = build["n"]
	for j in side - 1:
		for i in side - 1:
			var k := j * side + i
			mask[k] = 255 if _touches_slab(open, k, side) else clampi(mask[k], 1, 254)
	return mask

# How the terrain draws each patch the chunk meets, read for _drape: "draws" by patch key.
# O(patches the chunk meets).
func _read_drawn(ground: Dictionary, origin: Vector2, step_m := GROUND_STEP_M) -> void:
	if not ground.has("base") or _terrain == null or not _terrain.has_method("drawn_ground"):
		return
	var draws := {}
	var first: Vector2i = _terrain.patch_key_at(origin)
	var last: Vector2i = _terrain.patch_key_at(origin + Vector2.ONE * (int(ground["n"]) - 1) * step_m)
	for z in range(first.y, last.y + 1):
		for x in range(first.x, last.x + 1):
			var draw: Dictionary = _terrain.drawn_ground(Vector2i(x, z))
			draw["graded"] = (draw["graded"] as Array).duplicate()
			draws[Vector2i(x, z)] = draw
	ground["draws"] = draws
	ground["half"] = _terrain.terrain_world_size * 0.5
	ground["span"] = _terrain.patch_span_m

# Puts the ground lattice on the ground as the terrain draws it. On ungraded ground the graded
# query answers the bilinear source over its cells, but the terrain draws triangles over cells of
# its patch's step, split on the diagonal its patch uses (terrain.gd drawn_ground); in a twisted
# cell the two part by up to a quarter of the twist, enough to bury a hand-high carpet in one
# triangle and float it over the other. A tile drawn by graded cells keeps the query's ground.
# `samples` over 0 is the terrain cell to assume in place of the one drawn now.
# Runs on a worker, over what _read_drawn read. O(n^2).
static func _drape(ground: Dictionary, origin: Vector2, step_m := GROUND_STEP_M, samples := 0) -> void:
	if not ground.has("draws"):
		return
	var base: PackedFloat32Array = ground["base"]
	var first: Vector2i = ground["base_first"]
	var size: Vector2i = ground["base_size"]
	var cell: float = ground["cell_m"]
	var heights: PackedFloat32Array = ground["heights"]
	var n: int = ground["n"]
	var half: Vector2 = ground["half"]
	var span: float = ground["span"]
	var tile_samples := maxi(1, roundi(64.0 / cell))
	var draws: Dictionary = ground["draws"]
	for j in n:
		for i in n:
			var xz := origin + Vector2(i, j) * step_m
			var from_edge := xz + half
			var draw: Dictionary = draws[Vector2i(floori(from_edge.x / span), floori(from_edge.y / span))]
			var cells: bool = draw["cells"]
			if cells and (draw["graded"] as Array).has(Vector2i(floori(from_edge.x / 64.0), floori(from_edge.y / 64.0))):
				continue
			var g := from_edge / cell
			var fine := _bilinear(base, first, size, g, 1)
			var drawn := _triangle(base, first, size, g, clampi(samples if samples > 0 else int(draw["step"]), 1, tile_samples), cells)
			if is_nan(fine) or is_nan(drawn):
				continue
			heights[j * n + i] += drawn - fine
	ground["heights"] = heights

# The source at grid point `g` bilinear over cells of `step` samples; NAN outside the samples.
static func _bilinear(base: PackedFloat32Array, first: Vector2i, size: Vector2i, g: Vector2, step: int) -> float:
	var c := _corners(base, first, size, g, step)
	if c.is_empty():
		return NAN
	var f: Vector2 = c[4]
	return lerpf(lerpf(c[0], c[1], f.x), lerpf(c[2], c[3], f.x), f.y)

# The source at `g` on the triangles over cells of `step` samples: split on the (0, 0)-(1, 1)
# diagonal for graded cells, on (1, 0)-(0, 1) for a PlaneMesh.
static func _triangle(base: PackedFloat32Array, first: Vector2i, size: Vector2i, g: Vector2, step: int,
		cells: bool) -> float:
	var c := _corners(base, first, size, g, step)
	if c.is_empty():
		return NAN
	var f: Vector2 = c[4]
	if cells:
		return c[0] + f.x * (c[1] - c[0]) + f.y * (c[3] - c[1]) if f.x >= f.y \
			else c[0] + f.y * (c[2] - c[0]) + f.x * (c[3] - c[2])
	return c[0] + f.x * (c[1] - c[0]) + f.y * (c[2] - c[0]) if f.x + f.y <= 1.0 \
		else c[3] - (1.0 - f.x) * (c[3] - c[2]) - (1.0 - f.y) * (c[3] - c[1])

# The four corners (00, 10, 01, 11) of the `step`-sample cell around grid point `g` and the
# fraction in it; empty where the cell leaves the samples. Cells of a step start on the world's
# grid, whose index 0 is the world edge, as a patch's drawn cells do.
static func _corners(base: PackedFloat32Array, first: Vector2i, size: Vector2i, g: Vector2, step: int) -> Array:
	var cell := Vector2i(floori(g.x / step), floori(g.y / step)) * step
	var at := cell - first
	if at.x < 0 or at.y < 0 or at.x + step >= size.x or at.y + step >= size.y:
		return []
	var row := at.y * size.x
	var next := (at.y + step) * size.x
	return [base[row + at.x], base[row + at.x + step], base[next + at.x], base[next + at.x + step],
		(g - Vector2(cell)) / float(step)]

func _stamp_tile(build: Dictionary, cell: Vector2i) -> void:
	var origin: Vector2 = build["origin"]
	var tile_m := TILE_M
	var tile_lo := origin + Vector2(cell) * tile_m
	var tx := floori(tile_lo.x / tile_m)
	var tz := floori(tile_lo.y / tile_m)
	var tile_centre := tile_lo + Vector2.ONE * tile_m * 0.5
	# Which sets reach this tile: the jittered set at its corners and centre.
	var present := {}
	for corner in [Vector2(0, 0), Vector2(1, 0), Vector2(0, 1), Vector2(1, 1), Vector2(0.5, 0.5)]:
		var weights := _floor_weights(build, tile_lo + corner * tile_m)
		if weights.z > 0.0 or _near_shore(build, tile_lo + corner * tile_m):
			present["lakeshore"] = true
		if weights.z == 0.0 and weights.x > 0.0:
			if weights.y < 1.0:
				present["mesic"] = true
			if weights.y > 0.0:
				present["dry_heath"] = true
	# A tile with no open ground holds no land plants: its land sets' walk is skipped, as the
	# open lakes (water grows the shore set on its dry rim) would otherwise walk every shore
	# placement only to reject it. O(tile lattice points).
	var ground_kind := _tile_ground(build, tile_lo, tile_m) if not present.is_empty() else 0
	if ground_kind == 0:
		present.clear()
	if _bed_in(build, tile_lo, tile_m):
		_stamp_bed(build, cell, tile_lo, tile_m)
	if present.is_empty():
		return
	var h := _hash(tx, tz)
	var turn := (h >> 4) % 4
	var mirror := ((h >> 6) & 1) == 1
	var band: int = build["level"]
	var c := cos(turn * PI / 2.0)
	var s_ := sin(turn * PI / 2.0)
	var band_keys := _band_keys(band)
	# Past the patch switch only rocks, bedrock and logs draw: walk just those.
	var only_kept: bool = ground_kind == 2 or (band > 0
		and BANDS_M[band - 1] >= PATCH_SWITCH_M and not _patch_sets.is_empty())
	for set_name: String in present:
		var tiles: Array = _sets.get(set_name, [])
		if tiles.is_empty():
			continue
		var tile: Dictionary = tiles[_tile_index(set_name, tiles.size(), h, tile_centre)]
		var model: PackedInt32Array = tile["model"]
		var xs: PackedFloat32Array = tile["x"]
		var zs: PackedFloat32Array = tile["z"]
		var yaws: PackedFloat32Array = tile["yaw"]
		var sizes: PackedFloat32Array = tile["size"]
		var indices: PackedInt32Array = tile["kept"] if only_kept else PackedInt32Array()
		for n in (indices.size() if only_kept else model.size()):
			var i: int = indices[n] if only_kept else n
			var keys: Array = band_keys[model[i]]
			if keys.is_empty():
				continue
			var lx := xs[i]
			var yaw := yaws[i]
			if mirror:
				lx = -lx
				yaw = PI - yaw
			# local.rotated(-turn * PI / 2)
			var wx := lx * c + zs[i] * s_
			var wz := -lx * s_ + zs[i] * c
			var xz := tile_centre + Vector2(wx, wz)
			var stone := _loose_stone[model[i]] == 1
			var y := _height_at(build, xz)
			if set_name == "lakeshore" and not stone:
				if _random(xz) >= _shore_plant_share(build, xz):
					continue
				# Against a stone the lattice slopes up its side: root on the soil's own points.
				y = minf(y, _soil_height(build, xz))
			else:
				var cover := _cover_at(build, xz, stone)
				if cover <= 0.0 or _random(xz) >= cover or _set_at(build, xz) != set_name:
					continue
			var basis := Basis(Vector3.UP, yaw + turn * PI / 2.0).scaled(Vector3.ONE * sizes[i])
			if stone:
				# Its slab is the simulation's to know: _settle_stones, on the main thread.
				(build["stones"] as Array).append([cell, model[i], keys, xz, y, basis, sizes[i]])
				continue
			if _lies_flat[model[i]] == 1:
				basis = _ground_tilt(build, xz) * basis
			_place(build, cell, model[i], keys, Transform3D(basis, Vector3(xz.x, y, xz.y)))

# Which of a set's `count` tiles (or patches, cut from them in turn) stands at a 12 m tile's centre,
# from hash `h`. The lakeshore's come in SHORE_KINDS runs of equal length, one kind for a stretch
# of shore SHORE_KIND_M long: open sedge, willow and bog myrtle, stones (understory_tiles.py). O(1).
static func _tile_index(set_name: String, count: int, h: int, tile_centre: Vector2) -> int:
	if set_name != "lakeshore" or count % SHORE_KINDS != 0:
		return h % count
	var noise := _bed_noise(tile_centre / SHORE_KIND_M)
	var kind := 0 if noise < SHORE_KIND_CUTS.x else 1 if noise < SHORE_KIND_CUTS.y else 2
	var run := count / SHORE_KINDS
	return kind * run + h % run

# Stands the loose stones on their slab, or on the ground where there is none, and packs their
# groups, which hold nothing else. O(stones).
func _settle_stones(build: Dictionary) -> void:
	var solid := {}
	build["solid"] = solid
	for stone: Array in build["stones"]:
		var index: int = stone[1]
		var keys: Array = stone[2]
		var xz: Vector2 = stone[3]
		var y: float = stone[4]
		var basis: Basis = stone[5]
		var size: float = stone[6]
		var top: float = _sim.get_slab_height(xz)
		var on_slab := top > y
		if on_slab:
			# On slabs only the full stone draws. Let its existing 33–36 m
			# fade finish without replacing it with a dark reduced dot.
			if keys[0] != _models[index]:
				continue
			var bounds: AABB = _bounds[_models[index]]
			var reach := maxf(0.1, bounds.size.x * size * 0.5)
			var dx: float = _sim.get_slab_height(xz + Vector2(reach, 0.0)) - _sim.get_slab_height(xz - Vector2(reach, 0.0))
			var dz: float = _sim.get_slab_height(xz + Vector2(0.0, reach)) - _sim.get_slab_height(xz - Vector2(0.0, reach))
			basis = Basis(Quaternion(Vector3.UP, Vector3(-dx, 2.0 * reach, -dz).normalized())) * basis
			y = maxf(y, top - bounds.end.y * size * 0.32)
		elif _lies_flat[index] == 1:
			basis = _ground_tilt(build, xz) * basis
		_add_solid(solid, index, size, xz, y)
		_place(build, stone[0], index, keys, Transform3D(basis, Vector3(xz.x, y, xz.y)), on_slab)
	for group: String in build["transforms"]:
		if not build["packed"].has(group):
			_pack_group(build, group)

# Keeps stone `index` in every square a car's side can touch it from, when it stands high enough.
func _add_solid(solid: Dictionary, index: int, size: float, xz: Vector2, y: float) -> void:
	var box: AABB = _bounds[_models[index]]
	if box.end.y * size < SOLID_HEIGHT_M:
		return
	var radius := (box.size.x + box.size.z) * 0.25 * size * SOLID_SHARE
	var reach := Vector2.ONE * (radius + SOLID_REACH_M)
	var low := Vector2i(((xz - reach) / SOLID_CELL_M).floor())
	var high := Vector2i(((xz + reach) / SOLID_CELL_M).floor())
	for cx in range(low.x, high.x + 1):
		for cz in range(low.y, high.y + 1):
			(solid.get_or_add(Vector2i(cx, cz), []) as Array).append(Vector4(xz.x, y, xz.y, radius))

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
				found.append_array(chunk.solid[square])
	return found

# Adds one plant of model `index` at `at` to each of its level `keys` in tile `cell`'s groups.
func _place(build: Dictionary, cell: Vector2i, index: int, keys: Array, at: Transform3D, full_only := false) -> void:
	var transforms: Dictionary = build["transforms"]
	for key: String in keys:
		if full_only and key != _models[index]:
			continue
		# A 12 m tile can straddle the entire full-model range uphill.
		# Only those full meshes use the same 6 m cells as the detail bound.
		var end_m := _level_end_m(key)
		var group := key
		if end_m == SMALL_SWITCH_M:
			group = "%s#%d,%d" % [key, floori(at.origin.x / DETAIL_CELL_M),
				floori(at.origin.z / DETAIL_CELL_M)]
		elif end_m > 0.0:
			group = "%s#%d,%d" % [key, cell.x, cell.y]
		(transforms.get_or_add(group, []) as Array).append(at)
		if key == IMPOSTOR_KEY or key == WATER_IMPOSTOR_KEY:
			var datum := _impostor_datum(index)
			if key == IMPOSTOR_KEY and _grouped(build, Vector2(at.origin.x, at.origin.z)):
				datum.a = 1.0
			(build[key] as Array).append(datum)

# A plant's impostor custom data: its array layer; a lying mat's impostor lies on the ground too
# (floor_impostor.gdshaderinc), a floating pad's lies on the water (2), and an upright plant's
# bends (its height in z). `a` is 1 where a group replaces it (_place).
func _impostor_datum(index: int) -> Color:
	return Color(_impostor_layers[_models[index]],
		2.0 if _water_form[index] == 2 else float(_lies_flat[index]), _impostor_sway(index), 0.0)

# The bed lattice's plants in a tile. O(lattice points in the tile).
func _stamp_bed(build: Dictionary, cell: Vector2i, lo: Vector2, size: float) -> void:
	var band_keys := _band_keys(build["level"])
	var first := Vector2i((lo / BED_STEP_M).round())
	var steps := int(round(size / BED_STEP_M))
	for j in steps:
		for i in steps:
			var plant := _bed_plant(build, first + Vector2i(i, j), GROUND_STEP_M)
			if plant.is_empty():
				continue
			var keys: Array = band_keys[plant[0]]
			if not keys.is_empty():
				_place(build, cell, plant[0], keys, plant[1])

# The plant at a lattice point as [model index, transform], or [] for open water. `step` is the
# ground lattice's. The same at every level: its place, model, turn and size come from the point.
func _bed_plant(build: Dictionary, point: Vector2i, step: float) -> Array:
	var xz := _bed_place(point)
	var reed := _bed_at(build, xz, 1)
	var lily := _bed_at(build, xz, 2)
	if reed + lily <= 0.0:
		return []
	var grain := _bed_hash(point.x, point.y + 7919)
	var kind := _bed_kind(reed, lily, xz, grain)
	if kind == 0 or _bed_models.size() <= kind or _bed_models[kind].is_empty():
		return []
	var h := _hash(point.x, point.y)
	var models := _bed_models[kind]
	var index := models[(h >> 3) % models.size()]
	var y := _water_height(build["ground"], build["origin"], step, xz, kind == 2)
	if is_nan(y):
		return []
	var basis := Basis(Vector3.UP, _unit(h >> 7) * TAU).scaled(Vector3.ONE * (0.86 + 0.28 * _unit(h >> 5)))
	return [index, Transform3D(basis, Vector3(xz.x, y, xz.y))]

# What stands at a point of the beds: 0 open water, 1 a reed, 2 a lily, 3 a club-rush, 4 a sedge, from the
# field's densities there and the plant's own `grain`, 0 to 1. water.gdshader water_plant_bed
# holds the same rule: change both.
static func _bed_kind(reed: float, lily: float, xz: Vector2, grain: float) -> int:
	var stand := _bed_noise(xz / BED_NOISE_M.x) * BED_NOISE_WEIGHTS.x \
		+ _bed_noise(xz / BED_NOISE_M.y + Vector2(37.0, 37.0)) * BED_NOISE_WEIGHTS.y
	var bar := 0.5 + (stand - 0.5) * BED_CONTRAST + (grain - 0.5) * BED_GRAIN
	var stock := _bed_noise(xz / BED_RUSH_M + Vector2(11.0, 11.0))
	if reed * BED_FILL.x > bar:
		return 4 if stock < BED_SEDGE else 1
	if lily * BED_FILL.y > bar:
		return 3 if stock > BED_RUSH else 2
	return 0

# water.gdshader water_plant_hash and water_plant_noise, bit for bit: an integer lattice hash, 0
# to 1, in 32-bit arithmetic, and smooth value noise on it.
static func _bed_hash(x: int, z: int) -> float:
	var h := (((x & 0xffffffff) * 1664525) ^ ((z & 0xffffffff) * 1013904223 + 0x9e3779b9)) & 0xffffffff
	h ^= h >> 16
	h = (h * 0x7feb352d) & 0xffffffff
	h ^= h >> 15
	return float(h & 0xffff) / 65535.0

## The shares of a hull's ground at `at`, pointing `along`, `half` its half sizes, that stand in stems (x) and
## in floating pads (y), 0 to 1, from a `get_water_plant_grid` round it. O(lattice points under it).
static func beds_under(grid: Dictionary, at: Vector2, along: Vector2, half: Vector2) -> Vector2:
	if grid.is_empty() or int(grid["width"]) == 0:
		return Vector2.ZERO
	var build := {"plants": grid}
	var across := Vector2(-along.y, along.x)
	var wide := half + Vector2.ONE * BED_CLUMP_M
	var reach := ceili(wide.length() / BED_STEP_M)
	var middle := Vector2i((at / BED_STEP_M).round())
	var all := 0
	var found := Vector2.ZERO
	for j in range(-reach, reach + 1):
		for i in range(-reach, reach + 1):
			var point := middle + Vector2i(i, j)
			var xz := _bed_place(point)
			var from := xz - at
			if absf(from.dot(across)) > wide.x or absf(from.dot(along)) > wide.y:
				continue
			all += 1
			var kind := _bed_kind(_bed_at(build, xz, 1), _bed_at(build, xz, 2), xz, _bed_hash(point.x, point.y + 7919))
			if kind == 2:
				found.y += 1.0
			elif kind > 0:
				found.x += 1.0
	return found / maxf(all, 1.0)

static func _bed_place(point: Vector2i) -> Vector2:
	var shift := Vector2(_bed_hash(point.x, point.y), _bed_hash(point.x + 7919, point.y)) - Vector2(0.5, 0.5)
	return (Vector2(point) + shift * 2.0 * BED_JITTER) * BED_STEP_M

static func _bed_noise(p: Vector2) -> float:
	var c := Vector2i(p.floor())
	var f := p - p.floor()
	var u := f * f * (Vector2(3.0, 3.0) - 2.0 * f)
	return lerpf(lerpf(_bed_hash(c.x, c.y), _bed_hash(c.x + 1, c.y), u.x),
		lerpf(_bed_hash(c.x, c.y + 1), _bed_hash(c.x + 1, c.y + 1), u.x), u.y)

# A hash's low bits as a share, 0 to 1.
static func _unit(h: int) -> float:
	return float(h % 10007) / 10007.0

# Any soil wins. A stone-only tile walks just the kept placements.
static func _tile_ground(build: Dictionary, lo: Vector2, size: float) -> int:
	var kind := 0
	var n: int = build["n"]
	var open: PackedByteArray = build["ground"]["open"]
	var first := ((lo - (build["origin"] as Vector2)) / GROUND_STEP_M).round()
	var span := int(size / GROUND_STEP_M)
	for j in range(maxi(int(first.y), 0), mini(int(first.y) + span + 1, n)):
		for i in range(maxi(int(first.x), 0), mini(int(first.x) + span + 1, n)):
			var sample := open[j * n + i]
			if sample == 1:
				return 1
			kind = maxi(kind, sample)
	return kind

# The camera distance past which a level keeps none of its plants (floor_fade.gdshaderinc): the
# full model's switch, and a reduced model's impostor switch; 0 for the levels that last to the
# ring's end.
func _level_end_m(key: String) -> float:
	if key == IMPOSTOR_KEY or key == WATER_IMPOSTOR_KEY:
		return 0.0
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


func _finish(build: Dictionary) -> void:
	var key: Vector2i = build["key"]
	var node := Node3D.new()
	node.name = "Chunk_%d_%d" % [key.x, key.y]
	var count := 0
	_settle_stones(build)
	var ranged: Array[RangedDraw] = []
	var level: int = build["level"]
	var nearest: float = 0.0 if level == 0 else BANDS_M[level - 1]
	for group: String in build["transforms"]:
		var packed: Dictionary = build["packed"][group]
		var name := group.get_slice("#", 0)
		if name == IMPOSTOR_KEY or name == WATER_IMPOSTOR_KEY:
			var cards := _impostor_draw(packed["count"], packed["buffer"],
				_water_impostor_material if name == WATER_IMPOSTOR_KEY else null)
			_stand_on(cards, build)
			if nearest >= IMPOSTOR_SWITCH_M:
				cards.set_instance_shader_parameter(&"floor_hold", true)
			node.add_child(cards)
			count += int(packed["count"])
			continue
		var mm := MultiMesh.new()
		mm.transform_format = MultiMesh.TRANSFORM_3D
		mm.use_colors = true
		mm.mesh = _mesh(name)
		mm.instance_count = packed["count"]
		mm.custom_aabb = packed["bounds"]
		mm.buffer = packed["buffer"]
		var draw := RangedDraw.new()
		draw.multimesh = mm
		_stand_on(draw, build)
		# A tile's draw of a level that ends hides once every plant in it lies past the end. The
		# visibility range measures to the draw's bounds centre, so the end reaches out by the
		# plant farthest from it: the cut then removes only plants the fade has already taken.
		if name.ends_with("_lod1") and nearest >= _switch_m(name):
			draw.set_instance_shader_parameter(&"floor_hold", true)
		var end_m := _level_end_m(name)
		if end_m > 0.0:
			draw.roots = packed["roots"]
			draw.end_squared = end_m * end_m
			ranged.append(draw)
			draw.visibility_range_end = end_m + float(packed["radius"])
		var sway := _sway_height(name)
		if sway > 0.0:
			draw.set_instance_shader_parameter(&"floor_sway_height_m", sway)
		var form := name.get_slice("_", 0)
		if OPEN_FORMS.has(form):
			draw.set_instance_shader_parameter(&"floor_open_sky", true)
		draw.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_ON \
			if not name.ends_with("_lod1") and (SHADOW_FORMS.has(form) or WATER_SHADOW_FORMS.has(form)) \
			else GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		node.add_child(draw)
		count += int(packed["count"])
	var duff := _add_duff(build["duff"], node)
	if duff != null:
		_stand_on(duff, build)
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
	var side: int = build["n"]
	chunk.previous_cover = chunk.cover if chunk.outgoing != null and not chunk.stale_cover else null
	chunk.stale_cover = false
	chunk.cover = Image.create_from_data(side, side, false, Image.FORMAT_R8, build["mask"])
	chunk.ground_revision = build["ground_revision"]
	chunk.wet = build["wet"]
	chunk.solid = build["solid"]
	chunk.biome_generation = build["biome_generation"]
	chunk.soil_generation = _sim.get_biome_generation(build.origin, CHUNK_M)
	node.visible = _near_shown
	add_child(node)
	if _debug:
		var field_bytes: PackedByteArray = build["field"].get("bytes", PackedByteArray())
		var stand_max := -1
		for k in range(1, field_bytes.size(), FIELD_CHANNELS):
			stand_max = maxi(stand_max, field_bytes[k])
		var biome_bytes: PackedByteArray = build["biome"].get("bytes", PackedByteArray())
		var cover_bytes: PackedByteArray = build["cover"]
		var open_bytes: PackedByteArray = build["ground"].get("open", PackedByteArray())
		var ids := {}
		for b in biome_bytes:
			ids[b] = int(ids.get(b, 0)) + 1
		print("UNDERSTORY frame %d chunk %s level %d: %d plants; n %d, open %d, cover max %d, stand max %d, biome %s" % [
			Engine.get_process_frames(), key, build["level"], count, build["n"], open_bytes.count(1),
			Array(cover_bytes).max() if cover_bytes.size() > 0 else -1,
			stand_max, ids])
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

func _impostor_sway(model_index: int) -> float:
	if _impostor_sways.size() != _models.size():
		_impostor_sways.resize(_models.size())
		_impostor_sways.fill(-1.0)
	if _impostor_sways[model_index] < 0.0:
		_impostor_sways[model_index] = _sway_height(_models[model_index] + "_lod1")
	return _impostor_sways[model_index]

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

# Its surface arrays, on the worker; empty where no cell has cover. O(n^2).
func _duff_arrays(build: Dictionary) -> Array:
	var n: int = build["n"]
	if n < 2 or (build["biome"] as Dictionary).is_empty():
		return []
	var cover: PackedByteArray = build["cover"]
	var heights: PackedFloat32Array = build["ground"]["heights"]
	var margin: PackedByteArray = build["ground"]["margin"]
	var origin: Vector2 = build["origin"]
	var surface := SurfaceTool.new()
	surface.begin(Mesh.PRIMITIVE_TRIANGLES)
	var any := false
	for j in n - 1:
		for i in n - 1:
			var k := [j * n + i, (j + 1) * n + i, j * n + i + 1, (j + 1) * n + i + 1]
			if cover[k[0]] == 0 and cover[k[1]] == 0 and cover[k[2]] == 0 and cover[k[3]] == 0:
				continue
			# Let the continuous terrain blend carry the margin. Alpha-hashed
			# litter on the same ramp would trace a second, stippled edge.
			if mini(mini(margin[k[0]], margin[k[1]]), mini(margin[k[2]], margin[k[3]])) < 255:
				continue
			any = true
			for corner in [0, 1, 2, 2, 1, 3]:
				var idx: int = k[corner]
				var xz := origin + Vector2(idx % n, idx / n) * GROUND_STEP_M
				var set_name := _set_at(build, xz)
				var colours: Array = DUFF.get(set_name, DUFF["mesic"])
				var duff := _duff(xz, colours)
				duff.a = cover[idx] / 255.0
				surface.set_normal(Vector3.UP)
				surface.set_color(duff)
				surface.set_uv(Vector2(colours[2].r, colours[2].g))
				surface.set_uv2(Vector2(colours[2].b, maxf(SET_NAMES.find(set_name), 0.0)))
				surface.add_vertex(Vector3(xz.x, heights[idx] + 0.01, xz.y))
	return surface.commit_to_arrays() if any else []

func _duff(xz: Vector2, colours: Array) -> Color:
	var noise := 0.5 + 0.5 * sin(xz.x * 7.1 + sin(xz.y * 5.3) * 2.0) * cos(xz.y * 6.7 + sin(xz.x * 4.1) * 2.0)
	noise = clampf((noise - 0.2) / 0.6, 0.0, 1.0)
	var duff: Color = colours[0].lerp(colours[1], noise)
	var grey := (duff.r + duff.g + duff.b) / 3.0
	return Color(lerpf(duff.r, grey, 0.35), lerpf(duff.g, grey, 0.35), lerpf(duff.b, grey, 0.35)) * 0.6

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

# Same sample centres and warp as floor_weights. Choose the set independently
# of the density test so scattered plants survive on both sides of a boundary.
func _floor_weights(build: Dictionary, xz: Vector2) -> Vector3:
	return _weights_at(build["biome"], xz)

# The raw shore weight, 0 to 1. O(1).
func _shore_weight(build: Dictionary, xz: Vector2) -> float:
	return _weights_at(build["biome"], xz, true).z

# Whether the shore lies within SHORE_STONE_REACH_M of a point. O(1).
func _near_shore(build: Dictionary, xz: Vector2) -> bool:
	for reach in [Vector2.ZERO, Vector2.RIGHT, Vector2.LEFT, Vector2.UP, Vector2.DOWN]:
		if _shore_weight(build, xz + reach * SHORE_STONE_REACH_M) >= SHORE_STONE_WEIGHT:
			return true
	return false

func _weights_at(biome: Dictionary, xz: Vector2, raw_shore := false) -> Vector3:
	var jitter := Vector2(sin(xz.x * 0.31 + sin(xz.y * 0.23) * 2.0), cos(xz.y * 0.29 + sin(xz.x * 0.19) * 2.0))
	var bounds: Vector4 = biome["world_bounds"]
	var w: int = biome["width"]
	var p := (xz + jitter * BORDER_JITTER_M - Vector2(bounds.x, bounds.y)) * (w / bounds.z) - Vector2.ONE * 0.5
	var i := floori(p.x)
	var j := floori(p.y)
	var f := p - Vector2(i, j)
	var bytes: PackedByteArray = biome["bytes"]
	var shore := _field_bilinear(bytes, w, i, j, i + 1, j + 1, f, 2)
	if raw_shore:
		return Vector3(0, 0, shore / 255.0)
	var forest := _field_bilinear(bytes, w, i, j, i + 1, j + 1, f, 0)
	if shore > 0.0:
		var bank := _shore_share(xz, shore / 255.0)
		if bank > 0.0:
			return Vector3(maxf(bank, smoothstep(0.12, 0.88, forest / 255.0)), 0, 1)
	if forest <= 30.6:
		return Vector3.ZERO
	var dry := _field_bilinear(bytes, w, i, j, i + 1, j + 1, f, 1)
	return Vector3(smoothstep(0.12, 0.88, forest / 255.0), dry / forest, 0)

# The bank's share of the ground from the shore weight at a point: understory_share.gdshaderinc
# understory_shore_share. O(1).
static func _shore_share(xz: Vector2, shore: float) -> float:
	var wander := (SHORE_WANDER.x * _wander(xz / SHORE_STRETCH) + SHORE_WANDER.y * _wander(xz)) \
		* smoothstep(0.0, 0.15, shore) * (1.0 - smoothstep(0.8, 1.0, shore))
	return smoothstep(SHORE_RAMP.x, SHORE_RAMP.y, shore + wander)

# The chance that a bank plant stands at a point: over the bank's cover it thins later than the
# soil under it, so single plants stand out among the grass, and it closes up against a stone,
# where the grass leaves the cell bare. O(1).
func _shore_plant_share(build: Dictionary, xz: Vector2) -> float:
	var n: int = build["n"]
	var g: Vector2 = ((xz - (build["origin"] as Vector2)) / GROUND_STEP_M).clamp(Vector2.ZERO, Vector2.ONE * (n - 1.001))
	var open: PackedByteArray = build["ground"]["open"]
	if open[int(round(g.y)) * n + int(round(g.x))] != 1:
		return 0.0
	if _touches_slab(open, int(g.y) * n + int(g.x), n):
		return SHORE_STONE_SHARE if _near_shore(build, xz) else 0.0
	return sqrt(_cover_at(build, xz, false)) if _set_at(build, xz) == "lakeshore" else 0.0

func _set_at(build: Dictionary, xz: Vector2) -> String:
	var weights := _floor_weights(build, xz)
	if weights.z > 0.0:
		return "lakeshore"
	if weights.x == 0.0:
		return ""
	if weights.y > 0.0 and (weights.y >= 1.0 or _random(xz + Vector2(7919, 17)) < weights.y):
		return "dry_heath"
	return "mesic"

# The bed's density at a point, 0 to 1: reeds for a rooted form (`water` 1), lilies for a
# floating one (2), bilinear between the texel centres. 0 without a field. O(1).
static func _bed_at(build: Dictionary, xz: Vector2, water: int) -> float:
	var grid: Dictionary = build.get("plants", {})
	if grid.is_empty():
		return 0.0
	var bytes: PackedByteArray = grid["reed" if water == 1 else "lily"]
	var w: int = grid["width"]
	var hh: int = grid["height"]
	var g := (xz - (grid["origin"] as Vector2)) / float(grid["texel_m"]) - Vector2(0.5, 0.5)
	var i := clampi(floori(g.x), 0, w - 1)
	var j := clampi(floori(g.y), 0, hh - 1)
	var i1 := mini(i + 1, w - 1)
	var j1 := mini(j + 1, hh - 1)
	var f := (g - Vector2(i, j)).clamp(Vector2.ZERO, Vector2.ONE)
	var top := lerpf(bytes[j * w + i], bytes[j * w + i1], f.x)
	var bottom := lerpf(bytes[j1 * w + i], bytes[j1 * w + i1], f.x)
	return lerpf(top, bottom, f.y) / 255.0

# Whether any field texel within reach of the square at `lo`, `size` a side, has a bed. O(texels
# under it).
static func _bed_in(build: Dictionary, lo: Vector2, size: float) -> bool:
	var grid: Dictionary = build.get("plants", {})
	if grid.is_empty():
		return false
	var w: int = grid["width"]
	var hh: int = grid["height"]
	var t: float = grid["texel_m"]
	var o: Vector2 = grid["origin"]
	var reed: PackedByteArray = grid["reed"]
	var lily: PackedByteArray = grid["lily"]
	var first := ((lo - o) / t).floor() - Vector2.ONE
	var last := ((lo + Vector2.ONE * size - o) / t).floor() + Vector2.ONE
	for j in range(maxi(int(first.y), 0), mini(int(last.y), hh - 1) + 1):
		for i in range(maxi(int(first.x), 0), mini(int(last.x), w - 1) + 1):
			if reed[j * w + i] > 0 or lily[j * w + i] > 0:
				return true
	return false

# 0 for a land form, 1 for a water form on the bed, 2 for one at the surface, by the first slice
# of its model name.
static func _water_kind(model_name: String) -> int:
	var form := model_name.get_slice("_", 0)
	if not WATER_FORMS.has(form):
		return 0
	return 2 if SURFACE_FORMS.has(form) else 1

# The height a water form stands at, at xz on the floor ground's lattice (take_floor_reading, `n`
# points of `step` from `origin`): FLOAT_M over the drawn water surface for a floating form (or
# SUNK_M under it for SUNK_SHARE of them, by a hash of xz), the bed for a rooted one, or
# WATER_ROOT_M under the surface where the bed lies deeper, read at the nearest lattice point.
# NAN where that point is land or shallower than WATER_MIN_DEPTH_M. O(1).
static func _water_height(ground: Dictionary, origin: Vector2, step: float, xz: Vector2, surface: bool) -> float:
	var depths: PackedFloat32Array = ground.get("water_depth", PackedFloat32Array())
	var n: int = ground.get("n", 0)
	if n == 0 or depths.size() != n * n:
		return NAN
	var g: Vector2 = ((xz - origin) / step).round().clamp(Vector2.ZERO, Vector2.ONE * (n - 1))
	var at := int(g.y) * n + int(g.x)
	var depth := depths[at]
	if depth < WATER_MIN_DEPTH_M:
		return NAN
	if surface:
		var sunk := float(_hash(int(xz.x * 100.0) + 7919, int(xz.y * 100.0)) % 10007) / 10007.0 < SUNK_SHARE
		return (ground["water_level"] as PackedFloat32Array)[at] + WATER_SURFACE_LIFT_M \
			+ (-SUNK_M if sunk else FLOAT_M)
	return maxf((ground["heights"] as PackedFloat32Array)[at],
		(ground["water_level"] as PackedFloat32Array)[at] - WATER_ROOT_M)

# The lattice already closes the actual stone. Keep the full soil share
# in joints; only the loose-stone distribution uses broad exposure.
static func _floor_share(build: Dictionary, xz: Vector2, stone := false) -> float:
	var field: Dictionary = build["field"]
	if field.is_empty():
		return 0.0
	var bounds: Vector4 = field["world_bounds"]
	var w: int = field["width"]
	var hh: int = field["height"]
	var g := Vector2((xz.x - bounds.x) / bounds.z * w - 0.5, (xz.y - bounds.y) / bounds.w * hh - 0.5)
	g = g.clamp(Vector2.ZERO, Vector2(w - 1, hh - 1))
	var i := mini(int(g.x), w - 1)
	var j := mini(int(g.y), hh - 1)
	var f := g - Vector2(i, j)
	var i1 := mini(i + 1, w - 1)
	var j1 := mini(j + 1, hh - 1)
	var bytes: PackedByteArray = field["bytes"]
	var root := _field_bilinear(bytes, w, i, j, i1, j1, f, 1) / 255.0
	var open_share := _field_bilinear(bytes, w, i, j, i1, j1, f, 2) / 255.0
	var wander := _wander(xz)
	var soil := lerpf(smoothstep(STAND_RAMP.x, STAND_RAMP.y, root * root - WANDER * wander), 1.0,
		open_share)
	var exposure := _field_bilinear(bytes, w, i, j, i1, j1, f, 3) / 255.0
	if not stone:
		# Keep heath in the sparse shade around exposed rock.
		return maxf(soil, 0.88 * smoothstep(0.035, 0.23, exposure))
	return (1.0 - _rock_share(exposure, wander)) * soil

# The exposed bedrock's share from the exposure and the wander at a point:
# understory_share.gdshaderinc understory_rock_share. O(1).
static func _rock_share(exposure: float, wander: float) -> float:
	return clampf(exposure + ROCK_WANDER * 4.0 * exposure * (1.0 - exposure) * wander, 0.0, 1.0)

# The stand ramp's wander, -1 to 1: understory_share.gdshaderinc understory_wander bit for bit
# (its 32-bit lattice hash masked to 32 bits here), value noise on a WANDER_M lattice. O(1).
static func _wander(xz: Vector2) -> float:
	var p := xz / WANDER_M
	var c := Vector2i(floori(p.x), floori(p.y))
	var f := p - Vector2(c)
	var u := f * f * (Vector2(3.0, 3.0) - 2.0 * f)
	var a := lerpf(_wander_hash(c.x, c.y), _wander_hash(c.x + 1, c.y), u.x)
	var b := lerpf(_wander_hash(c.x, c.y + 1), _wander_hash(c.x + 1, c.y + 1), u.x)
	return lerpf(a, b, u.y) * 2.0 - 1.0

static func _wander_hash(x: int, z: int) -> float:
	var h := (((x & MASK_32) * 0x27d4eb2d) & MASK_32) ^ (((z & MASK_32) * 0x165667b1) & MASK_32)
	h ^= h >> 15
	h = (h * 0x2c1b3c6d) & MASK_32
	h ^= h >> 12
	return float(h & 0xffff) / 65535.0

# Channel `c` of the RGBA8 field of width `w`, bilinear over the texels (i, j) to (i1, j1) at `f`.
static func _field_bilinear(bytes: PackedByteArray, w: int, i: int, j: int, i1: int, j1: int,
		f: Vector2, c: int) -> float:
	var a := lerpf(bytes[(j * w + i) * FIELD_CHANNELS + c], bytes[(j * w + i1) * FIELD_CHANNELS + c], f.x)
	var b := lerpf(bytes[(j1 * w + i) * FIELD_CHANNELS + c], bytes[(j1 * w + i1) * FIELD_CHANNELS + c], f.x)
	return lerpf(a, b, f.y)

# A clump spans its ground cell. Keep a root on the soil side from
# pushing leaves up through the adjacent lip. The grass uses the same cells.
static func _touches_slab(open: PackedByteArray, k: int, n: int) -> bool:
	return open[k] == 2 or open[k + 1] == 2 or open[k + n] == 2 or open[k + n + 1] == 2

# The cover lattice, bilinear.
func _cover_at(build: Dictionary, xz: Vector2, stone: bool) -> float:
	var n: int = build["n"]
	var g: Vector2 = ((xz - (build["origin"] as Vector2)) / GROUND_STEP_M).clamp(Vector2.ZERO, Vector2.ONE * (n - 1.001))
	var i := int(g.x)
	var j := int(g.y)
	var f := g - Vector2(i, j)
	var cover: PackedByteArray = build["cover"]
	# The nearest lattice point must be open ground, so plants keep off a road's edge.
	var open: PackedByteArray = build["ground"]["open"]
	var kind := open[int(round(g.y)) * n + int(round(g.x))]
	if kind != 1:
		return _floor_share(build, xz, true) if stone and kind == 2 else 0.0
	if not stone and _touches_slab(open, j * n + i, n):
		return 0.0
	return lerpf(lerpf(cover[j * n + i], cover[j * n + i + 1], f.x),
		lerpf(cover[(j + 1) * n + i], cover[(j + 1) * n + i + 1], f.x), f.y) / 255.0

# The rotation that turns up onto the ground's normal at xz, read over TILT_REACH_M either side.
func _ground_tilt(build: Dictionary, xz: Vector2) -> Basis:
	var dx := _height_at(build, xz + Vector2(TILT_REACH_M, 0.0)) - _height_at(build, xz - Vector2(TILT_REACH_M, 0.0))
	var dz := _height_at(build, xz + Vector2(0.0, TILT_REACH_M)) - _height_at(build, xz - Vector2(0.0, TILT_REACH_M))
	var normal := Vector3(-dx, 2.0 * TILT_REACH_M, -dz).normalized()
	return Basis(Quaternion(Vector3.UP, normal))

# The ground from a cell's soil corners alone, by their bilinear shares; INF in a cell clear of
# stone. O(1).
func _soil_height(build: Dictionary, xz: Vector2) -> float:
	var n: int = build["n"]
	var g: Vector2 = ((xz - (build["origin"] as Vector2)) / GROUND_STEP_M).clamp(Vector2.ZERO, Vector2.ONE * (n - 1.001))
	if not _touches_slab(build["ground"]["open"], int(g.y) * n + int(g.x), n):
		return INF
	var heights: PackedFloat32Array = build["ground"]["heights"]
	var open: PackedByteArray = build["ground"]["open"]
	var f := g - g.floor()
	var sum := 0.0
	var total := 0.0
	for corner in 4:
		var k := (int(g.y) + corner / 2) * n + int(g.x) + corner % 2
		if open[k] == 1:
			var share := (f.x if corner % 2 == 1 else 1.0 - f.x) * (f.y if corner > 1 else 1.0 - f.y)
			sum += heights[k] * share
			total += share
	return sum / total if total > 0.0 else INF

func _height_at(build: Dictionary, xz: Vector2) -> float:
	var n: int = build["n"]
	var step: float = build.get("step", GROUND_STEP_M)
	var g: Vector2 = ((xz - (build["origin"] as Vector2)) / step).clamp(Vector2.ZERO, Vector2.ONE * (n - 1.001))
	var i := int(g.x)
	var j := int(g.y)
	var f := g - Vector2(i, j)
	var heights: PackedFloat32Array = build["ground"]["heights"]
	return lerpf(lerpf(heights[j * n + i], heights[j * n + i + 1], f.x),
		lerpf(heights[(j + 1) * n + i], heights[(j + 1) * n + i + 1], f.x), f.y)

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

# A far chunk's ground stands at FAR_STEP_M; its patch cells then lay out in rows.
func _begin_far(job: Job, read: Dictionary) -> Dictionary:
	var ground: Dictionary = read["ground"]
	var build := {"key": job.key, "origin": job.origin, "ground": ground, "biome": read["biome"],
		"field": read["field"], "n": int(ground["n"]), "step": FAR_STEP_M, "transforms": [],
		"layers": [], "revision": job.revision, "water_transforms": [], "water_layers": [],
		"wet": job.wet, "ground_revision": job.ground_revision,
		"biome_generation": job.biome_generation, "strokes": job.strokes}
	if read.has("plants") and _far_water_material != null:
		build["plants"] = read["plants"]
	if _group_first >= 0:
		_read_drawn(ground, job.origin, FAR_STEP_M)
	return build

# The cover lattice's rows first (FAR_STEP_M, as a near chunk's cover at GROUND_STEP_M), then the
# patch cells' rows, then, over a field with a bed, the water lattice's rows.
# On a worker thread, under _lay's rule.
func _lay_far(build: Dictionary) -> void:
	var n: int = build["n"]
	var cover := PackedByteArray()
	cover.resize(2 * n * n)
	build["cover"] = cover
	if n == 0 or (build["biome"] as Dictionary).is_empty():
		return
	var cells := int(FAR_CHUNK_M / PATCH_STEP_M)
	var water_rows := int(round(FAR_CHUNK_M / BED_STEP_M)) \
		if _bed_in(build, build["origin"], FAR_CHUNK_M) else 0
	# Groups' rows follow, every GROUP_M; none without a group bake.
	var group_cells := int(FAR_CHUNK_M / GROUP_M) if _group_first >= 0 else 0
	for j in n + cells + water_rows + group_cells:
		if j == n and _group_first >= 0:
			# Groups do not overlap, so ground over them shows: they stand on the triangles the
			# terrain draws, taken at its finest as the camera meets them at the handover.
			_drape(build["ground"], build["origin"], FAR_STEP_M, 1)
		if j < n:
			_far_cover_row(build, j)
		elif j < n + cells:
			for i in cells:
				_place_patch(build, Vector2i(i, j - n))
		elif j < n + cells + water_rows:
			_far_water_row(build, j - n - cells)
		else:
			for i in group_cells:
				_place_group(build, Vector2i(i, j - n - cells - water_rows))
	build["buffer"] = _buffer(build["transforms"], build["layers"])
	build["water_buffer"] = _buffer(build["water_transforms"], build["water_layers"])

# One row of the bed lattice over a far chunk, each plant as its impostor. O(points in the row).
func _far_water_row(build: Dictionary, row: int) -> void:
	var first := Vector2i(((build["origin"] as Vector2) / BED_STEP_M).round())
	var transforms: Array = build["water_transforms"]
	var layers: Array = build["water_layers"]
	for i in int(round(FAR_CHUNK_M / BED_STEP_M)):
		var plant := _bed_plant(build, first + Vector2i(i, row), FAR_STEP_M)
		if plant.is_empty() or not _impostor_layers.has(_models[plant[0]]):
			continue
		transforms.append(plant[1])
		layers.append(_impostor_datum(plant[0]))

func _far_cover_row(build: Dictionary, j: int) -> void:
	var n: int = build["n"]
	var origin: Vector2 = build["origin"]
	var open: PackedByteArray = build["ground"]["open"]
	var cover: PackedByteArray = build["cover"]
	var margin: PackedByteArray = build["ground"]["margin"]
	for i in n:
		var k := j * n + i
		cover[2 * k + 1] = margin[k]
		var xz := origin + Vector2(i, j) * FAR_STEP_M
		if open[j * n + i] == 1:
			var weights := _floor_weights(build, xz)
			if weights.x > 0.0:
				var share := 1.0 if weights.z > 0.0 else _floor_share(build, xz)
				cover[2 * k] = int(weights.x * share * 255.0)

# Whether the GROUP_BLOCK_M block around a point draws groups: every GROUP_M lattice point of it lies
# in the GROUP_SET alone, by the biome map, so near and far chunks agree. O(1), once a block a build.
func _grouped(build: Dictionary, xz: Vector2) -> bool:
	if _group_first < 0:
		return false
	var blocks: Dictionary = build.get_or_add("grouped", {})
	var block := Vector2i((xz / GROUP_BLOCK_M).floor())
	if not blocks.has(block):
		var pure := true
		for i in 9:
			var weights := _floor_weights(build, Vector2(block) * GROUP_BLOCK_M
				+ Vector2(i % 3, i / 3) * GROUP_BLOCK_M * 0.5)
			pure = pure and weights.y == 0.0 and weights.z == 0.0
		blocks[block] = pure
	return blocks[block]

# One GROUP_M cell in a grouped block: the group of the tile _stamp_tile stamps there, on the same
# turn and mirror, sheared along the ground's slope so its plants stand upright at their plan
# points on the hillside, as the near ones do. A mirrored tile turns each plant rather than
# reflecting it; the group reflects them.
func _place_group(build: Dictionary, cell: Vector2i) -> void:
	var origin: Vector2 = build["origin"]
	var xz := origin + (Vector2(cell) + Vector2(0.5, 0.5)) * GROUP_M
	if not _grouped(build, xz) or not _cover_near(build, xz, GROUP_M * 0.5):
		return
	var tile := Vector2i((xz / TILE_M).floor())
	var h := _hash(tile.x, tile.y)
	var tiles: Array = _sets[GROUP_SET]
	var turn := ((h >> 4) % 4) * PI / 2.0
	var c := roundf(cos(turn))
	var s := roundf(sin(turn))
	var flip := -1.0 if ((h >> 6) & 1) == 1 else 1.0
	# The tile's own x and z axes in the world (_stamp_tile's wx, wz).
	var across := Vector2(c, -s) * flip
	var along := Vector2(s, c)
	var from_centre := xz - (Vector2(tile) + Vector2(0.5, 0.5)) * TILE_M
	var square := _tile_square(Vector2(from_centre.dot(across), from_centre.dot(along)))
	var side := int(TILE_M / GROUP_M)
	var layer: int = _group_first + (h % tiles.size()) * side * side + square.y * side + square.x
	# The square's heights on the cover lattice, FAR_STEP_M apart: the group lies on the plane
	# through its centre at their slope, and comes nearer the camera by the most the ground rises
	# over that plane, which else hid whole squares wherever the ground dips.
	var y := _height_at(build, xz)
	var heights := PackedFloat32Array()
	for i in 9:
		heights.append(_height_at(build, xz + Vector2(i % 3 - 1, i / 3 - 1) * FAR_STEP_M) - y)
	var slope := Vector2(heights[5] - heights[3], heights[7] - heights[1]) / GROUP_M
	var over := 0.0
	for i in 9:
		over = maxf(over, heights[i] - slope.dot(Vector2(i % 3 - 1, i / 3 - 1) * FAR_STEP_M))
	(build["transforms"] as Array).append(Transform3D(Basis(
		Vector3(across.x, slope.dot(across), across.y), Vector3.UP,
		Vector3(along.x, slope.dot(along), along.y)), Vector3(xz.x, y, xz.y)))
	(build["layers"] as Array).append(Color(layer, over, 0.0, GROUP_SEED))

# Whether the far cover lattice has any floor within `reach` of a point.
func _cover_near(build: Dictionary, xz: Vector2, reach: float) -> bool:
	var n: int = build["n"]
	var cover: PackedByteArray = build["cover"]
	var origin: Vector2 = build["origin"]
	var lo := ((xz - origin - Vector2.ONE * reach) / FAR_STEP_M).floor()
	var hi := ((xz - origin + Vector2.ONE * reach) / FAR_STEP_M).ceil()
	for j in range(clampi(int(lo.y), 0, n - 1), clampi(int(hi.y), 0, n - 1) + 1):
		for i in range(clampi(int(lo.x), 0, n - 1), clampi(int(hi.x), 0, n - 1) + 1):
			if cover[2 * (j * n + i)] > 0:
				return true
	return false

# One PATCH_STEP_M cell: a patch of the set at a point moved from the cell's centre, wherever the
# cover lattice within its reach has any; its variant, offset, turn and edge seed from the
# cell's hash. The shader frays it by the lattice and rounds its edge.
func _place_patch(build: Dictionary, cell: Vector2i) -> void:
	var origin: Vector2 = build["origin"]
	if _grouped(build, origin + (Vector2(cell) + Vector2(0.5, 0.5)) * PATCH_STEP_M):
		return
	var key := Vector2i(floori(origin.x / PATCH_STEP_M), floori(origin.y / PATCH_STEP_M)) + cell
	var h := _hash(key.x, key.y)
	var h2 := _hash(key.y + 7919, key.x - 104729)
	var shift := Vector2(float(h2 % 1000) / 1000.0, float((h2 >> 10) % 1000) / 1000.0) - Vector2(0.5, 0.5)
	var xz: Vector2 = origin + (Vector2(cell) + Vector2(0.5, 0.5) + shift * 2.0 * PATCH_JITTER) * PATCH_STEP_M
	var set_name := _set_at(build, xz)
	var layers: Array = _patch_sets.get(set_name, [])
	var tile_centre := ((xz / TILE_M).floor() + Vector2(0.5, 0.5)) * TILE_M
	if layers.is_empty():
		return
	var reach := PATCH_M * 0.5
	if not _cover_near(build, xz, reach):
		return
	# The ground's slope across the patch (height per metre along world x and z).
	var slope := Vector2(_height_at(build, xz + Vector2(reach, 0.0)) - _height_at(build, xz - Vector2(reach, 0.0)),
		_height_at(build, xz + Vector2(0.0, reach)) - _height_at(build, xz - Vector2(0.0, reach))) / PATCH_M
	# A patch lies on its ground, PATCH_M a side along the slope, but the cells step PATCH_STEP_M
	# across the map: down a slope of grade g a cell holds sqrt(1 + g^2) times as much ground, and
	# past a 0.75 grade one patch no longer covers it, so the steep ground between showed as dark
	# gaps in a band on a rock face. Such a cell lays its patches along the fall line, as many as
	# keep each one's share of the slope within PATCH_SLOPE_SHARE_M.
	var count := mini(ceili(sqrt(1.0 + slope.length_squared()) * PATCH_STEP_M / PATCH_SLOPE_SHARE_M),
		PATCH_SLOPE_MOST)
	var fall := slope.normalized() * PATCH_STEP_M
	for k in count:
		var at := xz + fall * ((k + 0.5) / count - 0.5)
		var hk := h if k == 0 else _hash(h, k)
		var turn := float((hk >> 4) % 3600) / 3600.0 * TAU
		(build["transforms"] as Array).append(Transform3D(Basis(Vector3.UP, turn),
			Vector3(at.x, _height_at(build, at), at.y)))
		# The slope turned into the patch's own frame (its basis turns world x, z by `turn`), for
		# the shader's ground plane; `a` seeds its ragged edge.
		(build["layers"] as Array).append(Color(layers[_tile_index(set_name, layers.size(), hk, tile_centre)],
			cos(turn) * slope.x - sin(turn) * slope.y, sin(turn) * slope.x + cos(turn) * slope.y,
			float(((h2 >> 20) + 337 * k) % 1000) / 1000.0))

func _finish_far(build: Dictionary, distance_m: float) -> void:
	var key: Vector2i = build["key"]
	var old: Node3D = _far[key].node if _far.has(key) else null
	var node: MultiMeshInstance3D = null
	var list: Array = build["transforms"]
	if not list.is_empty():
		# The chunk's own material: the patch material with its cover lattice.
		var material := _patch_material.duplicate() as ShaderMaterial
		var n: int = build["n"]
		material.set_shader_parameter("patch_cover", ImageTexture.create_from_image(
			Image.create_from_data(n, n, false, Image.FORMAT_RG8, build["cover"])))
		var origin: Vector2 = build["origin"]
		material.set_shader_parameter("patch_cover_bounds", Vector4(origin.x - 0.5 * FAR_STEP_M,
			origin.y - 0.5 * FAR_STEP_M, n * FAR_STEP_M, n * FAR_STEP_M))
		node = _impostor_draw(list.size(), build["buffer"], material, _patch_quad)
		_stand_on(node, build)
	var land := node
	var water_draw: MultiMeshInstance3D
	var water_list: Array = build["water_transforms"]
	if not water_list.is_empty():
		var water := _impostor_draw(water_list.size(), build["water_buffer"], _far_water_material)
		water_draw = water
		_stand_on(water, build)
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
	_far[key] = {"progress": 0 if stage else 1, "outgoing": old, "land": land, "water": water_draw, "node": node, "revision": build["revision"], "ground": build["ground_revision"],
		"soil_generation": _sim.get_biome_generation(build.origin, FAR_CHUNK_M),
		"wet": build["wet"], "biome": build["biome_generation"]}
	_publish_children(key)
	if _debug:
		print("UNDERSTORY frame %d far %s water %d" % [Engine.get_process_frames(), key,
			water_list.size()])

static func _random(xz: Vector2) -> float:
	return float(_hash(int(xz.x * 100.0), int(xz.y * 100.0)) % 10007) / 10007.0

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
	# Texel i holds lattice point origin + i * GROUND_STEP_M: the texture's texel centres sit on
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
