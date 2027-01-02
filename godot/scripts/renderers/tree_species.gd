# SPDX-License-Identifier: GPL-3.0-or-later

## Decorative species mesh catalogue, ordered by the Rust placement species IDs.
## Owns mesh construction independently of patch residency and instance placement.
extends RefCounted

# Matches the renderers' idiom. A bare SceneLighting class_name reference needs Godot's
# global class cache, which a freshly cloned checkout has not built yet.
const SceneLightingConfig := preload("res://scripts/core/scene_lighting.gd")
const WindowMaterials := preload("res://scripts/renderers/window_materials.gd")
const FlowerDrift := preload("res://scripts/renderers/flower_drift.gd")
const VegetationPack := preload("res://scripts/renderers/vegetation_pack.gd")

# Species ordinals must match vegetation_api.rs.
const CONIFER := 0
const BROADLEAF := 1
const BUSH := 2
const ROCK := 3
const SPECIES_COUNT := 4
# The bushes end with the garden members from GARDEN_FIRST_VARIANT (garden_plant_test.gd checks
# them).
const VARIANT_COUNTS := [12, 21, 26, 12]
# Variants the appearance seed may pick when no brush named one. Bush variants past these are
# named yard plants, which the generator must never scatter through a forest, and the broadleaves
# past these are the NAMED_TREES, which a mix or a brush names.
const SEED_VARIANT_COUNTS := [12, 12, 6, 6]

# Distances over which trees stop receiving cast shadows, as metres inside the sun's shadow range.
# Every tree casts its impostor's silhouette, so trees can receive as far as the shadow maps
# reach; the canopy shade term takes over past them.
const TREE_RECEIVE_FADE_M := 80.0
const TREE_RECEIVE_MARGIN_M := 20.0
# Distances over which each tree hands over from its branched level to its impostor, by its own
# distance to the camera; see vegetation_wind.gdshaderinc. At 1080p and a 75-degree field of view
# a 15 m tree covers 70 px at the start and 53 px at the end, against 128 px baked views (64 in
# older packs); a high-resolution screen shows it at twice that or more.
const TREE_CROSSFADE_M := 50.0
# Distance past which no tree is drawn, and the band each tree dissolves over before it. The
# ground takes the stand over across the same band; see CANOPY_FAR_SIDE_RATIO.
const TREE_FAR_M := 4500.0
const TREE_FAR_FADE_M := 500.0
# An authored crown is open, and past the shadow range it is a few thin pixels over a sunlit
# floor. There a real crown's gaps are below a pixel and a stand reads as solid, and the old
# closed domes covered twice the screen share of these crowns at the same density. So a far
# crown grows from its size at the shadow range to CROWN_GROWTH times it over CROWN_GROWTH_SPAN_M.
# The handover and every cast shadow are nearer, so neither sees the growth.
const CROWN_GROWTH := 1.6
const CROWN_GROWTH_SPAN_M := 1000.0
# Past the trees the terrain shader stands in for them by mixing toward one crown albedo by the
# share of each sight line a random stand of the published crown coverage would stop; see
# terrain.gdshader. The ratio is a crown's side area over its top area, which is near one for
# these crowns. The drawn crowns have grown by CROWN_GROWTH there, so the stand-in's crowns take
# its square as their area. The albedo is fitted to the Kuopio forests drawn as trees to 16 km, seen
# from 7 km straight down and 9 km at 46 degrees, at 7:47, at midday and overcast, against the
# stand-in with a black albedo, which splits the coverage from the crown brightness. One albedo
# cannot meet every weather: it is weighted to the sun, and overcast forest is 2-3 levels of 255 light.
const CANOPY_FAR_SIDE_RATIO := 1.0
const CANOPY_FAR_CROWN_AREA := CROWN_GROWTH * CROWN_GROWTH
const CANOPY_FAR_ALBEDO := Vector3(0.110, 0.156, 0.098)
# Relative albedo spread between neighbouring far crowns. Drawn trees differ crown to crown
# where one albedo draws a flat patch.
const CANOPY_FAR_SPECKLE := 0.8
const TREE_CROSSFADE_END_M := 200.0
# Distance a tree starts to hand over from its full branched level to the reduced one, and the
# band it dissolves over, by its own distance like the impostor handover; see vegetation.gd.
const TREE_NEAR_DETAIL_M := 45.0
const TREE_DETAIL_FADE_M := 10.0
# Distance a canopy tree casts from its branched level out to; past it, from its impostor. See
# vegetation_wind.gdshaderinc for why, and vegetation.gd for the patches that submit to the shadow
# pass. Shadow cost grows with the area of this disc: 30 m instead of 60 m saves 0.7-1.7 ms of a
# frame on Kuopio's roads, for slightly more solid tree shadows between the two.
const TREE_SHADOW_HANDOVER_M := 30.0
# Distance within which an impostor's shadow blends the three baked views around the light; see
# vegetation_impostor_shadow.gdshader.
const TREE_SHADOW_BLEND_M := 150.0

# Share of its baked albedo an impostor keeps, conifer first, so that it renders to the near
# level's luminance. Fitted over the poses of vegetation_level_match_test.gd.
const IMPOSTOR_RADIANCE_MATCH := [1.025, 1.188]
# Volume response of an impostor, conifer first, as (turn gain, wrap floor, wrap gain); see
# vegetation_impostor.gdshader. Fitted with the radiance match above over the same poses, on
# the authored trees.
const IMPOSTOR_VOLUME := [Vector3(0.0, 0.0, 1.55), Vector3(1.4, 0.0, 1.0)]
# One baked impostor per near variant, so a tree keeps its own shape across the handover. Four
# shared forms stood in for 24 variants, and each tree changed into another as the camera closed.
const IMPOSTOR_SPECIES_NAMES := ["conifer", "broadleaf"]


# The art and the tools these comments name (tools/model_trees.py and the rest) live in the
# vegetation repository, which builds the vegetation packs (VEG-54).
# Canopy trees are authored in Blender by tools/model_trees.py and converted by
# tools/prepare_tree_models.py into the vegetation pack (vegetation_pack.gd); the folder
# constants are relative to its vegetation/ folder. Each species has a major and a minor form: two of each three
# variants take the major one, which matches the order of Finnish growing stock (pine leads
# spruce, birch leads aspen). Each form has FORM_MODELS models, which its variants cycle through.
const TREE_MODEL_DIR := "trees/"
const CANOPY_FORMS := [["pine", "spruce"], ["birch", "aspen"]]
# Share of its texture-mean leaf albedo each form keeps. The texture means came from bright
# photo foliage and put a lone pine or birch above the meadow under it: from the air a closed
# stand rendered at 0.78-0.87 of the meadow, against 0.30-0.50 in the green-field forest-edge
# photos, and the sun added twice the meadow's light to a lone pine. Spruce, at a leaf Y of 0.101,
# renders at 0.35 of the meadow and anchors the set. The others keep their reflectance relative
# to it as typical green-band leaf reflectance puts it: pine 1.4, birch 1.8 and aspen 1.7 times
# spruce. Applied by the near cards' material and, per layer, by the baked impostors.
# The grey alder and the rowan keep the aspen's share.
const LEAF_ALBEDO_SCALE := {"pine": 0.874, "birch": 0.585, "aspen": 0.529, "alder": 0.529,
	"rowan": 0.529}
# The rock variants past the boulders: three stumps, then three fallen trunks (edits.rs).
const STUMP_FIRST_VARIANT := 6
const TRUNK_FIRST_VARIANT := 9
const FORM_MODELS := 3
# The trees only a mix or a brush names: FORM_MODELS models each, one broadleaf variant a model
# from NAMED_FIRST_VARIANT on, and their heights (edits.rs mirrors them). A pack draws the leading
# ones it models; for the others it draws the birch of NAMED_STAND_INS, scaled to the named tree's
# height, at every distance.
const NAMED_TREES: Array[String] = ["alder", "rowan", "snag"]
const NAMED_TREE_LABELS: Array[String] = ["Grey alder", "Rowan", "Dead tree"]
const NAMED_FIRST_VARIANT := 12
const NAMED_HEIGHTS_M: Array[float] = [11.170, 9.645, 13.767, 7.922, 10.617, 7.029,
	16.500, 7.624, 13.502]
const NAMED_STAND_INS: Array[int] = [0, 1, 3, 0, 1, 3, 0, 1, 3]
# Sway weight of the trunk top, as the procedural trunks carried it. Everything farther from the
# trunk takes the rest in proportion to its reach, so branch tips and their cards sway fully.
const TRUNK_TOP_WEIGHT := 0.16

# Yard plants from tools/model_landscape.py, converted like the trees: the bush variants from
# LANDSCAPE_FIRST_VARIANT on, in the order of the named brush presets in vegetation_api/brush.rs.
# Then the clipped hedge's three models from tools/model_hedge.py, one metre long, which a line lays
# end to end, and the yard flowers from tools/model_flowers.py. The patch product picks a module's
# model from its position (vegetation_product.rs): every model shares its end profiles, so any one
# joins any other. The three hedge pins were a low, a medium and a tall hedge once; saves still
# name all three, and all three draw the one hedge.
const LANDSCAPE_MODEL_DIR := "landscape/"
const LANDSCAPE_FORMS := ["lilac", "spirea", "rose", "cotoneaster", "mugo", "juniper",
	"hedge", "hedge", "hedge",
	"peony", "lupine", "phlox", "hydrangea", "rhododendron", "summer_flowers"]
const LANDSCAPE_FIRST_VARIANT := 6
const HEDGE_FIRST_VARIANT := 12
const HEDGE_MODELS := 3
# Sway weight per metre above the ground. A shrub bends from its base like the ground plants; a
# clipped hedge is a dense block and barely moves.
const SHRUB_SWAY_PER_M := 0.18
const HEDGE_SWAY_PER_M := 0.03
# Where a hedge module leaves its full and its middle level, metres, each switch dissolving over
# SCATTER_FADE times its distance (hedge.gdshaderinc's): it is 32 pixels tall at the first and 12
# at the second.
const HEDGE_SWITCH_M: Array[float] = [24.0, 90.0]
# Where its shadow goes from the middle level to the last; the stream node keeps the middle one
# submitted 2 m further (HEDGE_SHADOW_M in layers/vegetation.rs).
const HEDGE_SHADOW_SWITCH_M := 16.0
# The distant hedge: one body per straight run of modules, from get_vegetation_hedge_runs. Its
# cross-section from foot to foot (across, up) follows tools/model_hedge.py's PROFILE, a little
# outside it where the leaves stand; its colour on top, linear, is what the last level's leaves
# average there, and the foot keeps HEDGE_RUN_FOOT_SHADE of it.
const HEDGE_RUN_HEIGHT_M := 1.55
const HEDGE_RUN_PROFILE: Array[Vector2] = [Vector2(-0.40, 0.0), Vector2(-0.60, 0.55), Vector2(-0.58, 1.05),
	Vector2(-0.26, 1.52), Vector2(0.26, 1.52), Vector2(0.58, 1.05), Vector2(0.60, 0.55), Vector2(0.40, 0.0)]
const HEDGE_RUN_COLOR := Color(0.052, 0.125, 0.017)
const HEDGE_RUN_FOOT_SHADE := 0.47
# The leaf chroma every foliage shader keeps (FOLIAGE_CHROMA, foliage_colour.gdshaderinc).
const FOLIAGE_CHROMA := 0.78
# The leaf chroma share per tree form where it is not FOLIAGE_CHROMA: birch and aspen are a
# lighter yellow-green than the conifers in the Kuopio references (foliage_colour.gdshaderinc).
# At their full chroma, 1.0, they drew lime crowns through every stand (VEG-51).
const LEAF_CHROMA := {"birch": 0.8, "aspen": 0.8, "alder": 0.8, "rowan": 0.8,
	"snag": 1.0}
# modelled_named_trees(), once counted: the drawn pack is fixed for the run.
static var _named_tree_count := -1
static var _hedge_run_mesh: ArrayMesh
# Garden and yard plants (`VEG-41`): the models repository's plants, converted by
# tools/prepare_garden_models.py into GARDEN_MODEL_DIR with garden.json. They are bush variants
# from GARDEN_FIRST_VARIANT on, after the flowers, in garden.json's member order: the converter's
# fixed slot order (FAMILIES in tools/prepare_garden_models.py), up to the last member imported, a
# member not imported yet holding its slot as a reserved entry that draws nothing and that nothing
# plants, so no stored pin or saved plant moves when it arrives. GARDEN_MEMBERS mirrors that list
# (and edits.rs's GARDEN_MEMBERS); garden_plant_test.gd checks the three agree.
const GARDEN_MODEL_DIR := "res://assets/models/vegetation/garden/"
const GARDEN_FIRST_VARIANT := 21
const GARDEN_MEMBERS: Array[String] = [
	"punaherukka", "punaherukka_nuori", "omenapuu_vanha", "omenapuu_kalteva", "omenapuu_nuori"]
# Screen pixels per radian at 1080p and the 75-degree field of view (vegetation.gd's 703.7 px/rad):
# a plant `h` metres tall covers GARDEN_PX_PER_RAD * h / d pixels at `d` metres. The models'
# switches are stated in these pixels.
const GARDEN_PX_PER_RAD := 703.7
# The last tier is drawn down to this many pixels, or to GARDEN_RANGE_M (vegetation.gd's
# bushes' range at the High level, the fine tier's reach), whichever is nearer, and dissolves on its way there.
const GARDEN_FAR_PX := 2.0
const GARDEN_RANGE_M := 420.0
# A switch at `d` dissolves over [d, GARDEN_FADE d]; garden_plant.gdshaderinc's GARDEN_FADE.
const GARDEN_FADE := 1.2
# Per directory and member: [the merged near mesh, the far mesh]; per directory and family: the
# material pair; and every garden material, for set_crossfade.
static var _garden_meshes: Dictionary = {}
static var _garden_materials: Dictionary = {}
static var _garden_material_list: Array[ShaderMaterial] = []
static var _scatter_reported := false
# The junipers and spruce saplings scattered through forests, from tools/model_saplings.py: bush
# variants SCATTER_FIRST_VARIANT on, three levels each. A pack without them draws none.
const SAPLING_MODEL_DIR := "saplings/"
const SCATTER_FIRST_VARIANT := 4
const SCATTER_FORMS: Array[String] = ["wild_juniper", "sapling"]
# Where a plant leaves its full and its middle level, metres; each switch dissolves over
# SCATTER_FADE times its distance (scatter_plant.gdshaderinc's). A 1.6 m sapling is 28 pixels
# tall at the first and 9 at the second.
const SAPLING_SWITCH_M: Array[float] = [40.0, 120.0]
const SCATTER_FADE := 1.2
const SCATTER_SWAY_PER_M := 0.25
static var _hedge_reported := false
# Granite boulders from tools/model_landscape.py, on one tiled stone texture.
const ROCK_MODEL_DIR := "rocks/"
# The forest floor from tools/model_understory.py. Card plants (bilberry, fern) convert like the
# trees; moss, mossy granite, litter and logs are opaque on one shared atlas. They are drawn as
# composed patches (scripts/benchmarks/understory_patch.gd), never one by one in the plant pool.
const UNDERSTORY_MODEL_DIR := "understory/"
const IMPOSTOR_DIR := "impostors/"
# The opaque floor models' materials by "fade"/"solid" and level ("_lod1" for the reduced one):
# understory_floor.gd sets each level its own hand-over band.
static var _understory_materials := {}
static var _understory_source: StandardMaterial3D

# Per model directory, the converter's measured means of each form.
static var _model_info: Dictionary = {}
static var _empty_mesh: ArrayMesh
static var _rock_material: ShaderMaterial
static var _form_meshes: Dictionary = {}
# Per form, and per form plus "_lod1" for the reduced level: [wood, cards]. Every one of them is
# also in _canopy_materials for set_crossfade and set_detail.
static var _form_materials: Dictionary = {}
static var _canopy_materials: Array[ShaderMaterial] = []

static var _impostor_metadata: Dictionary = {}
static var _impostor_materials: Array[ShaderMaterial] = [null, null]
static var _impostor_shadow_materials: Array[ShaderMaterial] = [null, null]
static var _impostor_quad: QuadMesh

## Meshes indexed by species, variant, then level: canopy trees carry the full and the reduced
## level, understory and rocks one.
static func build_meshes() -> Array:
	var meshes: Array = []
	meshes.resize(SPECIES_COUNT)
	for species in range(SPECIES_COUNT):
		var variants: Array = []
		variants.resize(VARIANT_COUNTS[species])
		for variant in range(variants.size()):
			match species:
				CONIFER, BROADLEAF:
					variants[variant] = [_canopy_tree(species, variant, 0),
						_canopy_tree(species, variant, 1), _canopy_blend(species, variant)]
				BUSH:
					if variant >= GARDEN_FIRST_VARIANT:
						var garden := garden_meshes(GARDEN_MODEL_DIR, variant - GARDEN_FIRST_VARIANT)
						# The three near slots: the merged tiers, the last tier alone, and a tree's
						# two last tiers (a shrub's merged tiers again): the stream node's full,
						# reduced and blend levels.
						variants[variant] = [garden[0], garden[1], garden[2]]
						continue
					if is_hedge(species, variant) and has_hedge_model():
						variants[variant] = _hedge_meshes(variant - HEDGE_FIRST_VARIANT)
						continue
					if has_scatter_model(variant):
						variants[variant] = _scatter_meshes(variant)
						continue
					# The ground forms below SCATTER_FIRST_VARIANT are retired: their slots stay, so
					# every later variant keeps its number, and draw nothing.
					variants[variant] = [_no_pack_mesh() if variant < LANDSCAPE_FIRST_VARIANT
						else _landscape_plant(variant)]
				ROCK:
					variants[variant] = [_rock(variant)]
		meshes[species] = variants
	return meshes

## Authored form of one canopy variant, as "<form>_<model>".
static func canopy_model(species: int, variant: int) -> String:
	if is_named_tree(species, variant):
		var index := variant - NAMED_FIRST_VARIANT
		return "%s_%d" % [NAMED_TREES[index / FORM_MODELS], index % FORM_MODELS]
	var minor := variant % 3 == 2
	# Position of this variant among the variants that share its form.
	var index := variant / 3 if minor else variant / 3 * 2 + variant % 3
	return "%s_%d" % [CANOPY_FORMS[species][1 if minor else 0], index % FORM_MODELS]

static func is_named_tree(species: int, variant: int) -> bool:
	return species == BROADLEAF and variant >= NAMED_FIRST_VARIANT

## The player's name of a named tree's variant.
static func named_tree_label(variant: int) -> String:
	return NAMED_TREE_LABELS[(variant - NAMED_FIRST_VARIANT) / FORM_MODELS]

## How many of NAMED_TREES the drawn pack models, counted up to the first it lacks.
static func modelled_named_trees() -> int:
	if _named_tree_count < 0:
		_named_tree_count = 0
		while VegetationPack.available() and _named_tree_count < NAMED_TREES.size() \
				and FileAccess.file_exists(VegetationPack.path(
					TREE_MODEL_DIR + NAMED_TREES[_named_tree_count] + "_0.glb")):
			_named_tree_count += 1
	return _named_tree_count

## The named trees the drawn pack has no models for, as a player reads them: "grey alder or rowan".
static func missing_named_trees() -> String:
	return " or ".join(PackedStringArray(
		NAMED_TREE_LABELS.slice(modelled_named_trees()))).to_lower()

## Canopy variants of a species the drawn pack models itself; any past them draw a stand-in.
static func modelled_variants(species: int) -> int:
	return NAMED_FIRST_VARIANT + modelled_named_trees() * FORM_MODELS if species == BROADLEAF \
		else VARIANT_COUNTS[species]

## What a named tree draws where the pack lacks it: the birch variant and its scale.
static func _named_stand_in(variant: int) -> Array:
	var index := variant - NAMED_FIRST_VARIANT
	var birch := NAMED_STAND_INS[index]
	return [birch, NAMED_HEIGHTS_M[index] / _canopy_tree(BROADLEAF, birch, 0).get_aabb().size.y]

## One level of a stand-in: the birch's surfaces and materials, scaled. Startup only, O(vertices).
static func _named_stand_in_tree(variant: int, level: int) -> ArrayMesh:
	if not VegetationPack.available():
		return _no_pack_mesh()
	var key := canopy_model(BROADLEAF, variant) + ("_lod1" if level == 1 else "")
	if _form_meshes.has(key):
		return _form_meshes[key]
	var stand_in := _named_stand_in(variant)
	var source := _canopy_tree(BROADLEAF, stand_in[0], level)
	var grow := Transform3D(Basis.from_scale(Vector3.ONE * stand_in[1]), Vector3.ZERO)
	var mesh := ArrayMesh.new()
	for surface in range(source.get_surface_count()):
		var arrays := source.surface_get_arrays(surface)
		arrays[Mesh.ARRAY_VERTEX] = grow * (arrays[Mesh.ARRAY_VERTEX] as PackedVector3Array)
		mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
		mesh.surface_set_material(surface, source.surface_get_material(surface))
	_form_meshes[key] = mesh
	return mesh

## One authored tree at one level, loaded once per model and shared by the variants that cycle
## onto it. Level 1 is the reduced tree tools/model_trees.py exports beside the full one.
static func _canopy_tree(species: int, variant: int, level: int) -> ArrayMesh:
	if variant >= modelled_variants(species):
		return _named_stand_in_tree(variant, level)
	return _authored_mesh(TREE_MODEL_DIR, "trees.json",
		canopy_model(species, variant) + ("_lod1" if level == 1 else ""), -1.0)

## Both levels of one canopy model in one mesh: the full level's surfaces, then the reduced
## level's on their own materials. A patch inside the detail band draws this, and each tree
## shares its pixels between the two by its own distance. Startup only; the mesh holds a second
## copy of both levels' vertices, about 0.4 MB per model.
static func _canopy_blend(species: int, variant: int) -> ArrayMesh:
	var model := canopy_model(species, variant) + "_blend"
	if _form_meshes.has(model):
		return _form_meshes[model]
	var mesh := ArrayMesh.new()
	for level in [_canopy_tree(species, variant, 0), _canopy_tree(species, variant, 1)]:
		for surface in range(level.get_surface_count()):
			mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, level.surface_get_arrays(surface))
			mesh.surface_set_material(mesh.get_surface_count() - 1, level.surface_get_material(surface))
	_form_meshes[model] = mesh
	return mesh

## Whether a model variant of a species is a clipped hedge module. The flowers follow the
## hedges in the variant table, so the hedges are a range rather than everything past the first.
static func is_hedge(species: int, variant: int) -> bool:
	return species == BUSH and variant >= HEDGE_FIRST_VARIANT \
		and variant < HEDGE_FIRST_VARIANT + HEDGE_MODELS

## One yard plant. In a pack from before the one hedge (tools/model_hedge.py) every hedge module
## draws its medium one, rigid apart from a faint sway at its top.
static func _landscape_plant(variant: int) -> ArrayMesh:
	if is_hedge(BUSH, variant):
		return _authored_mesh(LANDSCAPE_MODEL_DIR, "landscape.json", "hedge_mid_0", HEDGE_SWAY_PER_M)
	return _planted_mesh(LANDSCAPE_FORMS[variant - LANDSCAPE_FIRST_VARIANT],
		variant >= HEDGE_FIRST_VARIANT + HEDGE_MODELS)

## One planted flower or shrub: the pack's model as FlowerDrift deals its cards out, and a
## shrub's own wood. Startup only, O(vertices).
static func _planted_mesh(form: String, blooming: bool) -> ArrayMesh:
	if not VegetationPack.available():
		return _no_pack_mesh()
	var key := form + "_planted"
	if _form_meshes.has(key):
		return _form_meshes[key]
	var info: Dictionary = _form_info(LANDSCAPE_MODEL_DIR, "landscape.json")[form]
	var authored := _authored_mesh(LANDSCAPE_MODEL_DIR, "landscape.json", form + "_0", SHRUB_SWAY_PER_M)
	var source := VegetationPack.mesh(LANDSCAPE_MODEL_DIR + form + "_0.glb")
	var mesh := ArrayMesh.new()
	for surface in range(source.get_surface_count()):
		if source.surface_get_material(surface).resource_name.ends_with("_foliage"):
			mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES,
				FlowerDrift.surface(form, source.surface_get_arrays(surface), info.leaf_mean, blooming), [], {},
				Mesh.ARRAY_CUSTOM_RGBA_FLOAT << Mesh.ARRAY_FORMAT_CUSTOM0_SHIFT)
			mesh.surface_set_material(mesh.get_surface_count() - 1, _planted_material(form, info,
				source.get_aabb().end.y))
		elif not FlowerDrift.DRIFTS.has(form):
			mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, authored.surface_get_arrays(surface))
			mesh.surface_set_material(mesh.get_surface_count() - 1, authored.surface_get_material(surface))
	_form_meshes[key] = mesh
	return mesh

static func _planted_material(form: String, info: Dictionary, height_m: float) -> ShaderMaterial:
	var material := ShaderMaterial.new()
	material.shader = preload("res://scripts/shaders/flower_drift.gdshader")
	material.set_shader_parameter("leaves", VegetationPack.texture(LANDSCAPE_MODEL_DIR + form + "_foliage.dds"))
	material.set_shader_parameter("leaf_mean", Vector3(info.leaf_mean[0], info.leaf_mean[1], info.leaf_mean[2]))
	material.set_shader_parameter("height_m", height_m)
	# A flower's leaves are modelled darker than the turf they stand in; a shrub's are not.
	material.set_shader_parameter("leaf_gain", 1.7 if FlowerDrift.DRIFTS.has(form) else 1.0)
	material.set_shader_parameter("thinning", 0.5 if FlowerDrift.DRIFTS.has(form) else 0.0)
	_apply_hedge_light(material)
	return material

## Authored model of one yard plant variant, as "<form>_<model>".
static func landscape_model(variant: int) -> String:
	return "%s_%d" % [LANDSCAPE_FORMS[variant - LANDSCAPE_FIRST_VARIANT],
		variant - HEDGE_FIRST_VARIANT if is_hedge(BUSH, variant) else 0]

## Without a vegetation pack every authored plant draws this: a mesh with no surfaces, so the
## catalogue and the plants stay as they are and nothing of them is drawn.
static func _no_pack_mesh() -> ArrayMesh:
	if _empty_mesh == null:
		_empty_mesh = ArrayMesh.new()
	return _empty_mesh

## Loads one converted model once and gives it the form's wind materials. `sway_per_m` below
## zero weights sway as a tree's: the trunk top takes TRUNK_TOP_WEIGHT and everything farther
## out takes the rest by its reach. Otherwise the weight grows with height above the ground.
## Startup only: O(vertices) to recolour and weight the imported surfaces.
static func _authored_mesh(directory: String, info_file: String, model: String,
		sway_per_m: float) -> ArrayMesh:
	if _form_meshes.has(model):
		return _form_meshes[model]
	if not VegetationPack.available():
		return _no_pack_mesh()
	var source := VegetationPack.mesh(directory + model + ".glb")
	# The form is the model name without its level suffix and its index.
	var base := model.trim_suffix("_lod1")
	var form := base.substr(0, base.rfind("_"))
	var materials := _form_material_pair(directory, info_file, form, base != model)
	var info: Dictionary = _form_info(directory, info_file)[form]
	var bounds := source.get_aabb()
	var reach := maxf(maxf(absf(bounds.position.x), absf(bounds.end.x)),
		maxf(absf(bounds.position.z), absf(bounds.end.z)))
	var mesh := ArrayMesh.new()
	for surface in range(source.get_surface_count()):
		var arrays := source.surface_get_arrays(surface)
		var cards := source.surface_get_material(surface).resource_name.ends_with("_foliage")
		var key: Array = info["leaf_mean" if cards else "bark_mean"]
		var vertices: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
		var colors: PackedColorArray = arrays[Mesh.ARRAY_COLOR]
		# The authored colour is crown occlusion on the cards and a tint on the bark. Scaled by the
		# texture mean it becomes the mean albedo the shaders and the distant levels expect, and
		# alpha becomes the sway weight.
		for i in range(vertices.size()):
			var at := vertices[i]
			var weight := clampf(TRUNK_TOP_WEIGHT * at.y / bounds.end.y
				+ (1.0 - TRUNK_TOP_WEIGHT) * Vector2(at.x, at.z).length() / reach, 0.0, 1.0) \
				if sway_per_m < 0.0 else clampf(at.y * sway_per_m, 0.0, 0.8)
			colors[i] = Color(colors[i].r * key[0], colors[i].g * key[1], colors[i].b * key[2], weight)
			if directory == UNDERSTORY_MODEL_DIR:
				colors[i] = _floor_contact_shade(colors[i], at.y)
		var kept := []
		kept.resize(Mesh.ARRAY_MAX)
		for channel in [Mesh.ARRAY_VERTEX, Mesh.ARRAY_NORMAL, Mesh.ARRAY_TEX_UV, Mesh.ARRAY_INDEX]:
			kept[channel] = arrays[channel]
		kept[Mesh.ARRAY_COLOR] = colors
		mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, kept)
		mesh.surface_set_material(mesh.get_surface_count() - 1, materials[1 if cards else 0])
	_form_meshes[model] = mesh
	return mesh

static func _form_info(directory: String, info_file: String) -> Dictionary:
	if not _model_info.has(directory):
		_model_info[directory] = VegetationPack.json(directory + info_file)
	return _model_info[directory]

## One wood and one card material per form and level, shared by its models and by every patch.
static func _form_material_pair(directory: String, info_file: String, form: String,
		reduced: bool) -> Array:
	var key := form + ("_lod1" if reduced else "")
	if not _form_materials.has(key):
		var info: Dictionary = _form_info(directory, info_file)[form]
		var wood := ShaderMaterial.new()
		wood.shader = preload("res://scripts/shaders/vegetation_wind.gdshader")
		wood.set_shader_parameter("bark_albedo", VegetationPack.texture(directory + form + "_bark.png"))
		wood.set_shader_parameter("bark_mean", Vector3(info.bark_mean[0], info.bark_mean[1], info.bark_mean[2]))
		var cards := ShaderMaterial.new()
		cards.shader = preload("res://scripts/shaders/vegetation_wind_cards.gdshader")
		cards.set_shader_parameter("foliage_mask", VegetationPack.texture(directory + form + "_foliage.dds"))
		cards.set_shader_parameter("leaf_mean", Vector3(info.leaf_mean[0], info.leaf_mean[1], info.leaf_mean[2]))
		cards.set_shader_parameter("leaf_depth_mean", info.leaf_depth_mean)
		if directory == UNDERSTORY_MODEL_DIR:
			cards.set_shader_parameter("leaf_specular", 0.0)
		# A uniform rather than the vertex colour, so the mesh the impostor bake reads, and its
		# digest, keep the unscaled leaves; the impostor takes the same share per layer.
		if directory == TREE_MODEL_DIR:
			cards.set_shader_parameter("leaf_albedo_scale", LEAF_ALBEDO_SCALE.get(form, 1.0))
			cards.set_shader_parameter("leaf_chroma", LEAF_CHROMA.get(form, FOLIAGE_CHROMA))
		for material in [wood, cards]:
			_apply_canopy_shading(material)
			_apply_wind_visibility(material)
			material.set_shader_parameter("reduced_level", reduced)
			_canopy_materials.append(material)
		_form_materials[key] = [wood, cards]
	return _form_materials[key]

## Whether the drawn pack carries the models of a scattered variant.
static func has_scatter_model(variant: int) -> bool:
	return variant >= SCATTER_FIRST_VARIANT and variant < LANDSCAPE_FIRST_VARIANT \
		and VegetationPack.available() and FileAccess.file_exists(VegetationPack.path(
			SAPLING_MODEL_DIR + SCATTER_FORMS[variant - SCATTER_FIRST_VARIANT] + "_0.glb"))

## Whether the drawn pack carries the hedge.
static func has_hedge_model() -> bool:
	return VegetationPack.available() \
		and FileAccess.file_exists(VegetationPack.path(LANDSCAPE_MODEL_DIR + "hedge_0.glb"))

## The stream node's detail distances of the scattered variants and the hedge
## (set_vegetation_scatter_detail): for each, where every plant draws its last level alone, then
## where none draws its full one.
static func scatter_detail_m() -> PackedFloat64Array:
	var distances := PackedFloat64Array()
	for variant in range(SCATTER_FIRST_VARIANT, LANDSCAPE_FIRST_VARIANT):
		var modelled := has_scatter_model(variant)
		for switch in [1, 0]:
			distances.append(SAPLING_SWITCH_M[switch] * SCATTER_FADE if modelled else 0.0)
	var hedge := has_hedge_model()
	for switch in [1, 0]:
		distances.append(HEDGE_SWITCH_M[switch] * SCATTER_FADE if hedge else 0.0)
	return distances

## One hedge model's meshes for the stream node's full, reduced and blend levels, merged as a
## scattered plant's. Its vertex colour is its own shade, which its material multiplies the leaf
## texture by.
static func _hedge_meshes(model: int) -> Array:
	var targets := [_scatter_buffers(), _scatter_buffers(), _scatter_buffers()]
	for level in range(3):
		var source := VegetationPack.mesh(LANDSCAPE_MODEL_DIR + "hedge_%d%s.glb" % [model, ["", "_lod1", "_lod2"][level]])
		var begin := 0.0 if level == 0 else HEDGE_SWITCH_M[level - 1]
		var end := HEDGE_SWITCH_M[level] if level < 2 else 100000.0
		var arrays := source.surface_get_arrays(0)
		# The merged mesh takes every level, the reduced one the last, the blend the two last.
		for target: int in [[0], [0, 2], [0, 1, 2]][level]:
			_scatter_append(targets[target], arrays, [1.0, 1.0, 1.0], Vector3(level, begin, end), HEDGE_SWAY_PER_M)
	var materials := [_hedge_material()]
	return targets.map(func(buffers: Dictionary) -> ArrayMesh: return _scatter_mesh([buffers], materials))

static func _hedge_material() -> ShaderMaterial:
	if not _form_materials.has("hedge"):
		var material := ShaderMaterial.new()
		material.shader = preload("res://scripts/shaders/hedge.gdshader")
		material.set_shader_parameter("leaves", VegetationPack.texture(LANDSCAPE_MODEL_DIR + "hedge_foliage.dds"))
		material.set_shader_parameter("shadow_switch_m", HEDGE_SHADOW_SWITCH_M)
		_apply_hedge_light(material)
		_form_materials["hedge"] = [material]
	return _form_materials["hedge"][0]

static func _apply_hedge_light(material: ShaderMaterial) -> void:
	material.set_shader_parameter("ground_shadow_ambient", SceneLightingConfig.GROUND_SHADOW_AMBIENT)
	_apply_canopy_shading(material)
	_apply_wind_visibility(material)
	_canopy_materials.append(material)

## Says once, in the log, that the drawn pack still has the old hedges.
static func report_hedge_fallback() -> void:
	if _hedge_reported or not VegetationPack.available() or has_hedge_model():
		return
	_hedge_reported = true
	print("Vegetation pack has no model for the hedge: drawing its old medium hedge")

## One scattered plant's meshes for the stream node's full, reduced and blend levels: all three
## levels merged, the last alone, and the two last. Two surfaces, wood and needles, each vertex
## carrying (level, takes over at, hands over at, 0) in CUSTOM0. Startup only, O(vertices).
static func _scatter_meshes(variant: int) -> Array:
	var form := SCATTER_FORMS[variant - SCATTER_FIRST_VARIANT]
	var info: Dictionary = _form_info(SAPLING_MODEL_DIR, "saplings.json")[form]
	var materials := _scatter_material_pair(form, info)
	var near := [_scatter_buffers(), _scatter_buffers()]
	var far := [_scatter_buffers(), _scatter_buffers()]
	var middle := [_scatter_buffers(), _scatter_buffers()]
	for level in range(3):
		var source := VegetationPack.mesh(SAPLING_MODEL_DIR + form + ["_0", "_0_lod1", "_0_lod2"][level] + ".glb")
		var begin := 0.0 if level == 0 else SAPLING_SWITCH_M[level - 1]
		# The last level hands over to nothing: the batch's own range ends it.
		var end := SAPLING_SWITCH_M[level] if level < 2 else 100000.0
		for surface in range(source.get_surface_count()):
			var cards := source.surface_get_material(surface).resource_name.ends_with("_foliage")
			var mean: Array = info["leaf_mean" if cards else "bark_mean"]
			var arrays := source.surface_get_arrays(surface)
			for target: Array in [near] + ([middle] if level > 0 else []) + ([far] if level == 2 else []):
				_scatter_append(target[1 if cards else 0], arrays, mean, Vector3(level, begin, end))
	return [_scatter_mesh(near, materials), _scatter_mesh(far, materials), _scatter_mesh(middle, materials)]

static func _scatter_buffers() -> Dictionary:
	return {"vertex": PackedVector3Array(), "normal": PackedVector3Array(), "color": PackedColorArray(),
		"uv": PackedVector2Array(), "uv2": PackedVector2Array(), "custom": PackedFloat32Array(),
		"index": PackedInt32Array()}

# Appends one level's surface, its colour scaled by the texture mean as _authored_mesh does.
static func _scatter_append(buffers: Dictionary, arrays: Array, mean: Array, level: Vector3,
		sway_per_m := SCATTER_SWAY_PER_M) -> void:
	# Packed arrays are values: each is taken out, grown and stored back.
	var points: PackedVector3Array = buffers.vertex
	var normals: PackedVector3Array = buffers.normal
	var colors: PackedColorArray = buffers.color
	var uvs: PackedVector2Array = buffers.uv
	var custom: PackedFloat32Array = buffers.custom
	var indices: PackedInt32Array = buffers.index
	var first := points.size()
	var vertices: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
	var shades: PackedColorArray = arrays[Mesh.ARRAY_COLOR]
	for i in range(vertices.size()):
		colors.append(Color(shades[i].r * mean[0], shades[i].g * mean[1], shades[i].b * mean[2],
			clampf(vertices[i].y * sway_per_m, 0.0, 0.8)))
		for lane: float in [level.x, level.y, level.z, 0.0]:
			custom.append(lane)
	points.append_array(vertices)
	normals.append_array(arrays[Mesh.ARRAY_NORMAL])
	uvs.append_array(arrays[Mesh.ARRAY_TEX_UV])
	for index: int in arrays[Mesh.ARRAY_INDEX]:
		indices.append(first + index)
	buffers.vertex = points
	buffers.normal = normals
	buffers.color = colors
	buffers.uv = uvs
	if arrays[Mesh.ARRAY_TEX_UV2] != null:
		var anchors: PackedVector2Array = buffers.uv2
		anchors.append_array(arrays[Mesh.ARRAY_TEX_UV2])
		buffers.uv2 = anchors
	buffers.custom = custom
	buffers.index = indices

static func _scatter_mesh(surfaces: Array, materials: Array) -> ArrayMesh:
	var mesh := ArrayMesh.new()
	for slot in range(surfaces.size()):
		var buffers: Dictionary = surfaces[slot]
		if buffers.vertex.is_empty():
			continue
		var arrays := []
		arrays.resize(Mesh.ARRAY_MAX)
		arrays[Mesh.ARRAY_VERTEX] = buffers.vertex
		arrays[Mesh.ARRAY_NORMAL] = buffers.normal
		arrays[Mesh.ARRAY_COLOR] = buffers.color
		arrays[Mesh.ARRAY_TEX_UV] = buffers.uv
		if not buffers.uv2.is_empty():
			arrays[Mesh.ARRAY_TEX_UV2] = buffers.uv2
		arrays[Mesh.ARRAY_CUSTOM0] = buffers.custom
		arrays[Mesh.ARRAY_INDEX] = buffers.index
		mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays, [], {},
			Mesh.ARRAY_CUSTOM_RGBA_FLOAT << Mesh.ARRAY_FORMAT_CUSTOM0_SHIFT)
		mesh.surface_set_material(mesh.get_surface_count() - 1, materials[slot])
	return mesh

static func _scatter_material_pair(form: String, info: Dictionary) -> Array:
	if not _form_materials.has(form):
		var wood := ShaderMaterial.new()
		wood.shader = preload("res://scripts/shaders/scatter_plant_wood.gdshader")
		wood.set_shader_parameter("bark_albedo", VegetationPack.texture(SAPLING_MODEL_DIR + form + "_bark.png"))
		wood.set_shader_parameter("bark_mean", Vector3(info.bark_mean[0], info.bark_mean[1], info.bark_mean[2]))
		var cards := ShaderMaterial.new()
		cards.shader = preload("res://scripts/shaders/scatter_plant_cards.gdshader")
		cards.set_shader_parameter("foliage_mask", VegetationPack.texture(SAPLING_MODEL_DIR + form + "_foliage.dds"))
		cards.set_shader_parameter("leaf_mean", Vector3(info.leaf_mean[0], info.leaf_mean[1], info.leaf_mean[2]))
		cards.set_shader_parameter("leaf_depth_mean", info.leaf_depth_mean)
		for material in [wood, cards]:
			material.set_shader_parameter("ground_shadow_ambient", SceneLightingConfig.GROUND_SHADOW_AMBIENT)
			_apply_canopy_shading(material)
			_apply_wind_visibility(material)
			_canopy_materials.append(material)
		_form_materials[form] = [wood, cards]
	return _form_materials[form]

## Says once, in the log, which scattered plants the drawn pack has no models for.
static func report_scatter_fallback() -> void:
	if _scatter_reported or not VegetationPack.available():
		return
	_scatter_reported = true
	var missing := PackedStringArray()
	for variant in range(SCATTER_FIRST_VARIANT, LANDSCAPE_FIRST_VARIANT):
		if not has_scatter_model(variant):
			missing.append(SCATTER_FORMS[variant - SCATTER_FIRST_VARIANT])
	if not missing.is_empty():
		print("Vegetation pack has no models for %s: they are not drawn" % " or ".join(missing))
	if modelled_named_trees() < NAMED_TREES.size():
		print("Vegetation pack has no %s: small birches are drawn instead" % missing_named_trees())
	for variant in range(NAMED_FIRST_VARIANT, modelled_variants(BROADLEAF), FORM_MODELS):
		if _impostor_source(BROADLEAF, variant)[1] != variant:
			print("Vegetation pack has no distant %s: small birches are drawn instead far away"
				% named_tree_label(variant).to_lower())

## garden.json of one garden directory (GARDEN_MODEL_DIR, or a test's fixture), parsed once.
static func garden_info(directory: String) -> Dictionary:
	# The garden ships in the game, not the vegetation pack: read its directory as it is.
	if not _model_info.has(directory):
		_model_info[directory] = JSON.parse_string(
			FileAccess.get_file_as_string(directory + "garden.json"))
	return _model_info[directory]

## Per tier of a garden.json member, (the distance it takes over at, the distance it hands over
## at), metres for 1080p and 75 degrees: tier n takes over at its switch_px, tier 0 at once; the
## last hands over to nothing at GARDEN_FAR_PX or GARDEN_RANGE_M, whichever is nearer, ending its
## dissolve there.
static func garden_switches_m(member: Dictionary) -> PackedVector2Array:
	var tiers: Array = member.tiers
	var height := float(member.height_m)
	var begins := PackedFloat32Array()
	for tier: Dictionary in tiers:
		begins.append(0.0 if tier.switch_px == null else GARDEN_PX_PER_RAD * height / float(tier.switch_px))
	var far := minf(GARDEN_PX_PER_RAD * height / GARDEN_FAR_PX, GARDEN_RANGE_M) / GARDEN_FADE
	var out := PackedVector2Array()
	for n in range(tiers.size()):
		out.append(Vector2(begins[n], begins[n + 1] if n + 1 < tiers.size() else far))
	return out

## Distance from which every plant of a member draws its last tier alone (the end of the last
## switch's dissolve): the stream node's detail distance for the member's variant. A patch draws
## the far mesh where none of its garden plants can be nearer.
static func garden_near_reach_m(member: Dictionary) -> float:
	if member.get("reserved", false):
		return 0.0
	var switches := garden_switches_m(member)
	return switches[switches.size() - 1].x * GARDEN_FADE

## Where a member's batch ends: the last tier's dissolve has ended there (0 for a reserved slot).
static func garden_range_m(member: Dictionary) -> float:
	if member.get("reserved", false):
		return 0.0
	var switches := garden_switches_m(member)
	return switches[switches.size() - 1].y * GARDEN_FADE

## Whether a member has a far tier (`VEG-41` round V41b): a tree whose 2 px distance passes the
## fine tier's GARDEN_RANGE_M. A shrub has none: the red currant's 2 px distance is about 472 m,
## 52 m past the fine tier, where it is under 2.3 px tall.
static func garden_has_far_tier(member: Dictionary) -> bool:
	return not member.get("reserved", false) and String(member.kind) == "tree" \
		and GARDEN_PX_PER_RAD * float(member.height_m) / GARDEN_FAR_PX > GARDEN_RANGE_M

## A member's far tier, (the distance it takes over at, the distance it is last drawn at): it takes
## over where the near batch's last tier begins to hand over (the dissolve to GARDEN_FADE times
## it), and it dissolves out to the member's 2 px distance, `703.7 h / 2` at the member's height
## (every switch of a member is stated at its height). (0, 0) without one.
static func garden_far_m(member: Dictionary) -> Vector2:
	if not garden_has_far_tier(member):
		return Vector2.ZERO
	var switches := garden_switches_m(member)
	return Vector2(switches[switches.size() - 1].y, GARDEN_PX_PER_RAD * float(member.height_m) / GARDEN_FAR_PX)

## Distance from which every plant of a tree member draws only its two last tiers (the end of
## the dissolve into the second to last): the stream node draws a patch's middle mesh from there
## to the reach (round V41b). 0 for a shrub, whose merged mesh ends at its reach.
static func garden_middle_m(member: Dictionary) -> float:
	if member.get("reserved", false) or String(member.kind) != "tree":
		return 0.0
	var switches := garden_switches_m(member)
	return switches[switches.size() - 2].x * GARDEN_FADE

## One garden member's meshes, [near, far, middle, far tier], loaded once: near merges every tier
## into one mesh of two surfaces (opaque, cutout), so a patch costs two draws whatever the tier
## count, each vertex carrying (tier, takes over at, hands over at, 0) in CUSTOM0 for the shader's
## per-plant pick; far is the last tier alone; middle (round V41b) a tree's two last tiers as
## the merged mesh carries them (a shrub's middle is its near mesh); the far tier (round V41b) a
## tree's last tier once more as one tier past it, taking over where the last hands over and
## dissolving out at the member's 2 px distance (garden_far_m), the coarse batch's mesh (an
## empty mesh without one). COLOR_0 (rgb tint or occlusion, alpha the sway weight) and TEXCOORD_1
## (branch phase, flutter) stay as authored; tangents are generated where the import has none, as
## the rocks'. Startup only, O(vertices + indices) of the member's tiers. A reserved slot (a member
## not imported yet) has empty meshes: no surface, so no draw.
static func garden_meshes(directory: String, index: int) -> Array:
	var info := garden_info(directory)
	var member: Dictionary = info.members[index]
	var key := directory + String(member.name)
	if _garden_meshes.has(key):
		return _garden_meshes[key]
	if member.get("reserved", false):
		_garden_meshes[key] = [ArrayMesh.new(), ArrayMesh.new(), ArrayMesh.new(), ArrayMesh.new()]
		return _garden_meshes[key]
	var materials := _garden_material_pair(directory, member.family)
	var switches := garden_switches_m(member)
	var tiers: Array = member.tiers
	var tree := String(member.kind) == "tree"
	var far_tier := garden_far_m(member)
	var near := [_garden_buffers(), _garden_buffers()]
	var far := [_garden_buffers(), _garden_buffers()]
	var middle := [_garden_buffers(), _garden_buffers()]
	var beyond := [_garden_buffers(), _garden_buffers()]
	for n in range(tiers.size()):
		var scene: Node = (load(directory + String(tiers[n].file)) as PackedScene).instantiate()
		var source: Mesh = (scene.find_children("*", "MeshInstance3D", true, false)[0] as MeshInstance3D).mesh
		scene.free()
		for surface in range(source.get_surface_count()):
			var cutout := source.surface_get_material(surface).resource_name.ends_with("_cutout")
			var arrays := source.surface_get_arrays(surface)
			if arrays[Mesh.ARRAY_TANGENT] == null or (arrays[Mesh.ARRAY_TANGENT] as PackedFloat32Array).is_empty():
				var tool := SurfaceTool.new()
				tool.create_from(source, surface)
				tool.generate_tangents()
				arrays = tool.commit_to_arrays()
			var tier := Vector4(n, switches[n].x, switches[n].y, 0.0)
			var slot := 1 if cutout else 0
			_garden_append(near[slot], arrays, tier)
			if tree and n >= tiers.size() - 2:
				_garden_append(middle[slot], arrays, tier)
			if n == tiers.size() - 1:
				_garden_append(far[slot], arrays, tier)
				if far_tier.y > 0.0:
					_garden_append(beyond[slot], arrays,
						Vector4(n + 1, far_tier.x, far_tier.y / GARDEN_FADE, 0.0))
	var merged := _garden_mesh(near, materials)
	var meshes := [merged, _garden_mesh(far, materials),
		_garden_mesh(middle, materials) if tree else merged, _garden_mesh(beyond, materials)]
	_garden_meshes[key] = meshes
	return meshes

static func _garden_buffers() -> Dictionary:
	return {"vertex": PackedVector3Array(), "normal": PackedVector3Array(),
		"tangent": PackedFloat32Array(), "color": PackedColorArray(), "uv": PackedVector2Array(),
		"uv2": PackedVector2Array(), "custom": PackedFloat32Array(), "index": PackedInt32Array()}

# Appends one tier's surface to a merged surface's buffers, its indices moved past what is there.
static func _garden_append(buffers: Dictionary, arrays: Array, tier: Vector4) -> void:
	var vertices: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
	var count := vertices.size()
	var first: int = (buffers.vertex as PackedVector3Array).size()
	var colors = arrays[Mesh.ARRAY_COLOR]
	if colors == null:
		colors = PackedColorArray()
		colors.resize(count)
		colors.fill(Color(1, 1, 1, 0))
	var uv2 = arrays[Mesh.ARRAY_TEX_UV2]
	if uv2 == null:
		uv2 = PackedVector2Array()
		uv2.resize(count)
	# Packed arrays are values: each is taken out, grown and stored back.
	for channel: Array in [["vertex", vertices], ["normal", arrays[Mesh.ARRAY_NORMAL]],
			["tangent", arrays[Mesh.ARRAY_TANGENT]], ["color", colors],
			["uv", arrays[Mesh.ARRAY_TEX_UV]], ["uv2", uv2]]:
		var grown = buffers[channel[0]]
		grown.append_array(channel[1])
		buffers[channel[0]] = grown
	var custom: PackedFloat32Array = buffers.custom
	var at := custom.size()
	custom.resize(at + count * 4)
	for i in range(count):
		custom[at + i * 4] = tier.x
		custom[at + i * 4 + 1] = tier.y
		custom[at + i * 4 + 2] = tier.z
		custom[at + i * 4 + 3] = 0.0
	buffers.custom = custom
	var indices: PackedInt32Array = arrays[Mesh.ARRAY_INDEX]
	var target: PackedInt32Array = buffers.index
	var start := target.size()
	target.resize(start + indices.size())
	for i in range(indices.size()):
		target[start + i] = indices[i] + first
	buffers.index = target

static func _garden_mesh(surfaces: Array, materials: Array) -> ArrayMesh:
	var mesh := ArrayMesh.new()
	for slot in range(2):
		var buffers: Dictionary = surfaces[slot]
		if buffers.vertex.is_empty():
			continue
		var arrays := []
		arrays.resize(Mesh.ARRAY_MAX)
		arrays[Mesh.ARRAY_VERTEX] = buffers.vertex
		arrays[Mesh.ARRAY_NORMAL] = buffers.normal
		arrays[Mesh.ARRAY_TANGENT] = buffers.tangent
		arrays[Mesh.ARRAY_COLOR] = buffers.color
		arrays[Mesh.ARRAY_TEX_UV] = buffers.uv
		arrays[Mesh.ARRAY_TEX_UV2] = buffers.uv2
		arrays[Mesh.ARRAY_CUSTOM0] = buffers.custom
		arrays[Mesh.ARRAY_INDEX] = buffers.index
		mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays, [], {},
			Mesh.ARRAY_CUSTOM_RGBA_FLOAT << Mesh.ARRAY_FORMAT_CUSTOM0_SHIFT)
		mesh.surface_set_material(mesh.get_surface_count() - 1, materials[slot])
	return mesh

## One opaque and one cutout material per garden family, shared by its members and every patch.
static func _garden_material_pair(directory: String, family: String) -> Array:
	var key := directory + family
	if not _garden_materials.has(key):
		var cutoff := float(garden_info(directory).families[family].alpha_cutoff)
		var opaque := ShaderMaterial.new()
		opaque.shader = preload("res://scripts/shaders/garden_plant_opaque.gdshader")
		opaque.set_shader_parameter("garden_albedo", load(directory + family + "_albedo.png"))
		opaque.set_shader_parameter("garden_normal", load(directory + family + "_normal.png"))
		opaque.set_shader_parameter("garden_orm", load(directory + family + "_orm.png"))
		var cutout := ShaderMaterial.new()
		cutout.shader = preload("res://scripts/shaders/garden_plant_cutout.gdshader")
		cutout.set_shader_parameter("garden_albedo", load(directory + family + "_cutout_albedo.dds"))
		cutout.set_shader_parameter("garden_normal", load(directory + family + "_cutout_normal.png"))
		cutout.set_shader_parameter("garden_orm", load(directory + family + "_cutout_orm.png"))
		cutout.set_shader_parameter("alpha_cutoff", cutoff)
		for material in [opaque, cutout]:
			# The shared sway's gate ends before the canopy's handover, as the trees' does.
			_apply_crossfade(material, TREE_CROSSFADE_END_M)
			_apply_wind_visibility(material)
			_garden_material_list.append(material)
		_garden_materials[key] = [opaque, cutout]
	return _garden_materials[key]

## The distant hedge run: a rounded body a unit metre long along +X, its base on the origin, light on
## top and dark at the foot as the modules are. The run's transform stretches it along the run and
## shears it up the slope; its shader varies it along the ground as the modules' does.
static func hedge_run_mesh() -> ArrayMesh:
	if _hedge_run_mesh != null:
		return _hedge_run_mesh
	var tool := SurfaceTool.new()
	tool.begin(Mesh.PRIMITIVE_TRIANGLES)
	var points := HEDGE_RUN_PROFILE.size()
	# hedge_run.gdshader moves the second ring from either end to HEDGE_RUN_TAPER_M inside it.
	for along: float in [-0.5, -0.49, 0.0, 0.49, 0.5]:
		for i in points:
			var at := HEDGE_RUN_PROFILE[i]
			var out := HEDGE_RUN_PROFILE[mini(i + 1, points - 1)] - HEDGE_RUN_PROFILE[maxi(i - 1, 0)]
			tool.set_normal(Vector3(0.0, -out.x, out.y).normalized())
			var shade: float = HEDGE_RUN_FOOT_SHADE + (1.0 - HEDGE_RUN_FOOT_SHADE) * smoothstep(
				0.0, HEDGE_RUN_HEIGHT_M, at.y)
			tool.set_color(Color(shade, shade, shade))
			tool.add_vertex(Vector3(along, at.y, at.x))
	for ring in 4:
		for i in points - 1:
			var first := ring * points + i
			for corner: int in [0, 1, points, 1, points + 1, points]:
				tool.add_index(first + corner)
	for i in range(1, points - 1):
		for corner: int in [0, i + 1, i, 4 * points, 4 * points + i, 4 * points + i + 1]:
			tool.add_index(corner)
	_hedge_run_mesh = tool.commit()
	var material := ShaderMaterial.new()
	material.shader = preload("res://scripts/shaders/hedge_run.gdshader")
	material.set_shader_parameter("run_color", Vector3(HEDGE_RUN_COLOR.r, HEDGE_RUN_COLOR.g, HEDGE_RUN_COLOR.b))
	_apply_hedge_light(material)
	_hedge_run_mesh.surface_set_material(0, material)
	return _hedge_run_mesh

static func impostor_form(species: int, variant: int) -> String:
	return "%s_%02d" % [IMPOSTOR_SPECIES_NAMES[species], variant]

## The baked form a variant's layer draws, the variant it was baked from and its scale: its own,
## or the stand-in's for a named tree the pack has not baked.
static func _impostor_source(species: int, variant: int) -> Array:
	var form := impostor_form(species, variant)
	if impostor_metadata().forms.has(form) or not is_named_tree(species, variant):
		return [form, variant, 1.0]
	var stand_in := _named_stand_in(variant)
	return [impostor_form(species, stand_in[0]), stand_in[0], stand_in[1]]

## One quad shared by every form; the shader reconstructs its object-space vertices.
## Without a vegetation pack, the mesh with no surfaces: the distant trees are not drawn either.
static func impostor_mesh() -> Mesh:
	if not VegetationPack.available():
		return _no_pack_mesh()
	if _impostor_quad == null:
		_impostor_quad = QuadMesh.new()
	return _impostor_quad

## Baked bounds and source digest, loaded once alongside the texture arrays.
static func impostor_metadata() -> Dictionary:
	if _impostor_metadata.is_empty():
		_impostor_metadata = VegetationPack.json(IMPOSTOR_DIR + "tree_impostors.json")
	return _impostor_metadata

## Each species shares two texture arrays and one material across all resident patches. The
## array layer is the near variant.
static func impostor_material(species: int) -> ShaderMaterial:
	if _impostor_materials[species] == null:
		var material := ShaderMaterial.new()
		material.shader = preload("res://scripts/shaders/vegetation_impostor.gdshader")
		_impostor_materials[species] = material
		# Nothing draws it without a pack (impostor_mesh): no textures, and no baked forms for
		# the product catalogue to bound.
		if not VegetationPack.available():
			material.set_shader_parameter("bounds_centre", PackedVector3Array())
			material.set_shader_parameter("bounds_size", PackedFloat32Array())
			return material
		var metadata := impostor_metadata()
		for channel in ["albedo", "normal"]:
			var images: Array[Image] = []
			for variant in range(VARIANT_COUNTS[species]):
				var texture := VegetationPack.texture(IMPOSTOR_DIR + "tree_impostor_%s_%s.dds"
					% [_impostor_source(species, variant)[0], channel])
				images.append(texture.get_image())
			var array := Texture2DArray.new()
			var error := array.create_from_images(images)
			assert(error == OK, "Cannot create tree impostor texture array")
			material.set_shader_parameter(channel + "_atlas", array)
		var centres := PackedVector3Array()
		var sizes := PackedFloat32Array()
		var leaf_scales := PackedFloat32Array()
		var leaf_chromas := PackedFloat32Array()
		for variant in range(VARIANT_COUNTS[species]):
			var source := _impostor_source(species, variant)
			var bounds: Dictionary = metadata.forms[source[0]]
			centres.append(Vector3(bounds.centre[0], bounds.centre[1], bounds.centre[2]) * source[2])
			sizes.append(bounds.size * source[2])
			var model := canopy_model(species, source[1])
			var form := model.substr(0, model.rfind("_"))
			leaf_scales.append(LEAF_ALBEDO_SCALE.get(form, 1.0))
			leaf_chromas.append(LEAF_CHROMA.get(form, FOLIAGE_CHROMA))
		material.set_shader_parameter("bounds_centre", centres)
		material.set_shader_parameter("bounds_size", sizes)
		material.set_shader_parameter("leaf_albedo_scale", leaf_scales)
		material.set_shader_parameter("leaf_chroma", leaf_chromas)
		material.set_shader_parameter("frame_bounds", _impostor_frame_bounds(species, metadata))
		material.set_shader_parameter("tree_frame_px", float(metadata.frame_px))
		material.set_shader_parameter("impostor_radiance_match", IMPOSTOR_RADIANCE_MATCH[species])
		var volume: Vector3 = IMPOSTOR_VOLUME[species]
		material.set_shader_parameter("volume_turn_gain", volume.x)
		material.set_shader_parameter("volume_wrap_floor", volume.y)
		material.set_shader_parameter("volume_wrap_gain", volume.z)
		# The authored range at every shadow level: the forest keeps its density.
		var growth_begin := SceneLightingConfig.SHADOW_MAX_DISTANCE_M
		material.set_shader_parameter("crown_growth", CROWN_GROWTH)
		material.set_shader_parameter("crown_growth_begin_m", growth_begin)
		material.set_shader_parameter("crown_growth_end_m", growth_begin + CROWN_GROWTH_SPAN_M)
		_apply_canopy_shading(material)
		_apply_far(material, TREE_FAR_M)
	return _impostor_materials[species]

## Each baked view's coverage rectangle, one texel per view and one row per form; the impostor
## crops its quad to them. See vegetation_impostor.gdshaderinc.
static func _impostor_frame_bounds(species: int, metadata: Dictionary) -> ImageTexture:
	var image := Image.create(64, VARIANT_COUNTS[species], false, Image.FORMAT_RGBAF)
	for variant in range(VARIANT_COUNTS[species]):
		var bounds: Array = metadata.forms[_impostor_source(species, variant)[0]].frame_bounds
		for view in range(64):
			var rect: Array = bounds[view]
			image.set_pixel(view, variant, Color(rect[0], rect[1], rect[2], rect[3]))
	return ImageTexture.create_from_image(image)

## The shadow caster for trees drawn as impostors: the same forms, faced to the light. Shares
## the impostor's texture arrays and bounds, so it adds no texture memory.
static func impostor_shadow_material(species: int) -> ShaderMaterial:
	if _impostor_shadow_materials[species] == null:
		var visible := impostor_material(species)
		var material := ShaderMaterial.new()
		material.shader = preload("res://scripts/shaders/vegetation_impostor_shadow.gdshader")
		for parameter in ["albedo_atlas", "bounds_centre", "bounds_size", "frame_bounds",
				"tree_frame_px"]:
			material.set_shader_parameter(parameter, visible.get_shader_parameter(parameter))
		material.set_shader_parameter("tree_shadow_handover_m", TREE_SHADOW_HANDOVER_M)
		material.set_shader_parameter("tree_shadow_blend_m", TREE_SHADOW_BLEND_M)
		_impostor_shadow_materials[species] = material
	return _impostor_shadow_materials[species]

## Moves the far fade of the impostors to end on `end_m`, as set_crossfade does for the handover.
## The ground's far canopy takes over there too (set_trees_end).
static func set_far(end_m: float) -> void:
	SceneLightingConfig.set_trees_end(end_m - TREE_FAR_FADE_M, end_m)
	for material in _impostor_materials:
		if material != null:
			_apply_far(material, end_m)

static func _apply_far(material: ShaderMaterial, end_m: float) -> void:
	material.set_shader_parameter("tree_far_begin_m", end_m - TREE_FAR_FADE_M)
	material.set_shader_parameter("tree_far_end_m", end_m)

## The ground half of the far fade, for one terrain material; where it lies is a global (set_far).
static func apply_far_canopy(material: ShaderMaterial) -> void:
	material.set_shader_parameter("canopy_far_side_ratio", CANOPY_FAR_SIDE_RATIO)
	material.set_shader_parameter("canopy_far_crown_area", CANOPY_FAR_CROWN_AREA)
	material.set_shader_parameter("canopy_far_albedo", CANOPY_FAR_ALBEDO)
	material.set_shader_parameter("canopy_far_speckle", CANOPY_FAR_SPECKLE)

## Moves the handover of every tree material to end on `end_m`. The renderer calls this with its
## own near range, so a probe override moves the shaders with the patch ranges.
static func set_crossfade(end_m: float) -> void:
	for material in [_impostor_materials[0], _impostor_materials[1]] \
			+ _canopy_materials + _garden_material_list:
		if material != null:
			_apply_crossfade(material, end_m)

static func _apply_crossfade(material: ShaderMaterial, end_m: float) -> void:
	material.set_shader_parameter("tree_crossfade_begin_m", end_m - TREE_CROSSFADE_M)
	material.set_shader_parameter("tree_crossfade_end_m", end_m)
	# Never nearer, so a stand looks the same at Low; farther at Ultra, as both levels must first have
	# handed over (vegetation_wind.gdshaderinc).
	material.set_shader_parameter("canopy_base_begin_m", maxf(end_m, TREE_CROSSFADE_END_M))

## Moves the handover of every branched tree material from its full to its reduced level to begin
## on `begin_m`. The renderer calls this with its own detail distance, as with set_crossfade.
static func set_detail(begin_m: float) -> void:
	for material in _canopy_materials:
		_apply_detail(material, begin_m)

static func _apply_detail(material: ShaderMaterial, begin_m: float) -> void:
	material.set_shader_parameter("tree_detail_begin_m", begin_m)
	material.set_shader_parameter("tree_detail_end_m", begin_m + TREE_DETAIL_FADE_M)

## Ties the canopy shading ramp to the distance trees stop receiving cast shadows. The term
## replaces the darkening those shadows stop supplying, so both use one pair of distances.
## Every material is built once at startup, so this is not on a per-frame path.
## Vertical field of view of the player camera, in degrees. The camera runs
## on the engine default, which this is; only a fast drive widens it, by too little to matter here.
## It feeds the one projection term the wind gate cannot read from a vertex built-in.
const CAMERA_FOV_DEG := 75.0

## Supplies the wind gate its projection term. The gate decides how much sway a tree keeps from
## how many pixels that sway covers, and reads the window size from `VIEWPORT_SIZE` itself, so
## this is the only part of the projection it needs and a resize needs no update. Materials are
## built once at startup, so this is not on a per-frame path.
static func _apply_wind_visibility(material: ShaderMaterial) -> void:
	material.set_shader_parameter(
		"camera_projection_scale", 1.0 / tan(deg_to_rad(CAMERA_FOV_DEG * 0.5))
	)

## Moves the distance every tree stops taking cast shadows at to the sun's shadow range in effect.
static func set_shadow_range() -> void:
	for material in _impostor_materials + _canopy_materials:
		if material != null:
			apply_shadow_range(material)

## The same for one material.
static func apply_shadow_range(material: ShaderMaterial) -> void:
	var receive_end := SceneLightingConfig.shadow_max_distance_m() - TREE_RECEIVE_MARGIN_M
	material.set_shader_parameter("tree_receive_begin_m", maxf(receive_end - TREE_RECEIVE_FADE_M, 0.0))
	material.set_shader_parameter("tree_receive_end_m", receive_end)

static func _apply_canopy_shading(material: ShaderMaterial) -> void:
	_apply_crossfade(material, TREE_CROSSFADE_END_M)
	material.set_shader_parameter("tree_shadow_handover_m", TREE_SHADOW_HANDOVER_M)
	_apply_detail(material, TREE_NEAR_DETAIL_M)
	apply_shadow_range(material)
	material.set_shader_parameter("canopy_shade", SceneLightingConfig.canopy_shade_strength())

## A stone or floor tile with mipmaps. These import without them, so past a few metres every pixel
## point-sampled the full tile: the albedo shimmered and the normals came out as noise, much of it
## facing away from the sun, which drew the rocks and the bedrock dark and blotchy from 30 m on.
## A normal map's mips are renormalised. Startup only: O(texels), once per tile.
static func _mipmapped(path: String, normal: bool) -> Texture2D:
	var texture := VegetationPack.texture(path)
	var image := texture.get_image()
	if image == null or image.has_mipmaps() or image.is_compressed():
		return texture
	image.generate_mipmaps(normal)
	return ImageTexture.create_from_image(image)

## One granite boulder. The shared stone tile carries the surface; vertex colour carries the
## lichen, the moss at the foot and the occlusion under it. Startup only.
static func _rock(variant: int) -> ArrayMesh:
	if not VegetationPack.available():
		return _no_pack_mesh()
	if variant >= STUMP_FIRST_VARIANT:
		# A pack from before the dead wood draws none.
		var model := "stump_%d" % (variant - STUMP_FIRST_VARIANT) if variant < TRUNK_FIRST_VARIANT \
			else "trunk_%d" % (variant - TRUNK_FIRST_VARIANT)
		if not FileAccess.file_exists(VegetationPack.path(UNDERSTORY_MODEL_DIR + model + ".glb")):
			return _no_pack_mesh()
		return _understory_opaque(model, "deadwood")
	if _rock_material == null:
		var source := StandardMaterial3D.new()
		source.vertex_color_use_as_albedo = true
		source.albedo_texture = _mipmapped(ROCK_MODEL_DIR + "rock_albedo.png", false)
		source.normal_enabled = true
		source.normal_texture = _mipmapped(ROCK_MODEL_DIR + "rock_normal.png", true)
		source.roughness = 0.9
		_rock_material = WindowMaterials.create(source)
	var source := VegetationPack.mesh(ROCK_MODEL_DIR + "rock_%d.glb" % variant)
	# The normal map needs tangents, which the exported model does not carry.
	var surface := SurfaceTool.new()
	surface.create_from(source, 0)
	surface.generate_tangents()
	surface.set_material(_rock_material)
	return surface.commit()

## One opaque forest-floor model on the shared understory atlas: vertex colour tints the atlas,
## as the rock material does. A model that fades (floor_fade.gdshaderinc) thins out with the
## carpet; a large one (bedrock, a log) keeps to its ring without thinning, because the ground it
## covers has no far colour of its own and showed through as the bedrock's square texels. Each
## level of a `kind` has its own material, so a full model and its reduced one hand over by distance.
## Startup only: O(vertices) for the tangents.
static func _understory_opaque(model: String, kind := "fade") -> ArrayMesh:
	if _form_meshes.has(model):
		return _form_meshes[model]
	if not VegetationPack.available():
		return _no_pack_mesh()
	var material_key := kind + ("_lod1" if model.ends_with("_lod1") else "")
	if _understory_source == null:
		_understory_source = StandardMaterial3D.new()
		_understory_source.vertex_color_use_as_albedo = true
		_understory_source.albedo_texture = _mipmapped(UNDERSTORY_MODEL_DIR + "understory_albedo.png", false)
		_understory_source.normal_enabled = true
		_understory_source.normal_texture = _mipmapped(UNDERSTORY_MODEL_DIR + "understory_normal.png", true)
		_understory_source.roughness = 0.92
	if not _understory_materials.has(material_key):
		# Dead wood stands and falls past the carpet's ring, as the boulders do.
		_understory_materials[material_key] = WindowMaterials.create(_understory_source) \
			if kind == "deadwood" else WindowMaterials.create(_understory_source, false,
			WindowMaterials.DEFAULT_BRIGHTNESS, Vector2.ZERO, false, true)
	var source_mesh := VegetationPack.mesh(UNDERSTORY_MODEL_DIR + model + ".glb")
	var surface := SurfaceTool.new()
	surface.create_from(source_mesh, 0)
	var arrays := surface.commit_to_arrays()
	var vertices: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
	var colors: PackedColorArray = arrays[Mesh.ARRAY_COLOR]
	for i in vertices.size():
		colors[i] = _floor_contact_shade(colors[i], vertices[i].y)
	arrays[Mesh.ARRAY_COLOR] = colors
	surface = SurfaceTool.new()
	surface.create_from_arrays(arrays)
	surface.generate_tangents()
	surface.set_material(_understory_materials[material_key])
	var mesh := surface.commit()
	_form_meshes[model] = mesh
	return mesh

## The floor's contact shade: a carpet a hand high is lit at its top and dark at its foot, where
## its neighbours hide the sky and the sun. The renderer has no occlusion of its own for it, so
## the models carry it in their colour, from FLOOR_FOOT_SHADE at the ground to none at
## FLOOR_SHADE_TOP_M. Alpha (the sway weight) is kept.
const FLOOR_FOOT_SHADE := 0.6
const FLOOR_SHADE_TOP_M := 0.3

static func _floor_contact_shade(color: Color, height_m: float) -> Color:
	var shade := lerpf(FLOOR_FOOT_SHADE, 1.0, smoothstep(-0.05, FLOOR_SHADE_TOP_M, height_m))
	return Color(color.r * shade, color.g * shade, color.b * shade, color.a)
