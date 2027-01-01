# SPDX-License-Identifier: GPL-3.0-or-later

## Resource half of spatial building LOD rendering. Rust owns candidate gathering, projection,
## hysteresis, grouping and the batches themselves: it draws them through the stream backend's
## pooled `RenderingServer` objects, in the world and in the water reflection's
## (`RENDER-32-L`). This script loads the tier meshes, builds each group's mesh and material
## override when Rust first names the group, and hands them over by RID.
extends Node3D

const BuildingMeshes := preload("res://scripts/renderers/building_meshes.gd")
const PackTextures := preload("res://scripts/renderers/pack_textures.gd")
const WindowMaterials := preload("res://scripts/renderers/window_materials.gd")
const SchemeMaterials := preload("res://scripts/renderers/scheme_materials.gd")
const GameSettings := preload("res://scripts/core/game_settings.gd")
const PipelineTemplate := preload("res://scripts/renderers/pipeline_template.gd")
const KioskPeople := preload("res://scripts/renderers/kiosk_people.gd")
const SolarPanels := preload("res://scripts/renderers/solar_panels.gd")

# What a scheme's channels show until their files are read.
const MEANWHILE := {"albedo": PackTextures.ALBEDO, "orm": PackTextures.ORM, "normal": PackTextures.NORMAL,
	"emission": PackTextures.EMISSION}

var simulation_node: Node
var catalog: Array = []
var meshes: Array = []
var resources: RefCounted
var generation := -1
var site_changes := {}
var site_generation := -1
# The asset files the meshes in `resources` were imported from.
var _imported_revision := 0
# What the last game scene imported, by reload_resources()'s names, and the asset files it was from:
# a new city after the main menu finds the same files under the same number and reads no model.
static var _kept: Dictionary = {}
static var _kept_revision := 0
var quality := 1
var evaluated_parts := 0
var queried_chunks := 0
var uploaded_bytes := 0
## Whether this frame's update found the simulation core busy and kept last frame's batches.
var core_busy := false
## The last frame's Rust microseconds (the perf channel): before the update, the update, the
## publication.
var timing: Dictionary = {}
var _source_parts: Dictionary = {}
# Authored surface materials of each loaded mesh, by mesh. The mesh itself draws converted
# copies (see _converted), and scheme bindings still match and vary the originals.
var _source_materials: Dictionary = {}
# The look each converted mesh carries, [window brightness, interior, lamp lens], and per [shared
# mesh, *look] the converted copy made when another part reuses that mesh with a different look.
var _mesh_looks: Dictionary = {}
var _look_variants: Dictionary = {}
# A mesh to its copy with solar panels (solar_panels.gd).
var _panelled: Dictionary = {}
var _scheme_variants: Dictionary = {}
# Batch keys pack tier/deserted/scheme into one int; the stride is the widest authored
# scheme table in this catalog, so a key stays unique across every part.
var _scheme_stride := 1
var _placeholder: Mesh
var _deserted_material: Material
var _sun: DirectionalLight3D
# The look registered per group, Vector4i(part, tier, deserted, scheme) -> [mesh, override]:
# keeps the resources alive while Rust draws with their RIDs.
var _looks: Dictionary = {}
var _reflection_scenario := RID()
var _linked := false
var _fresh := false
# The next groups drawn are a loaded city's: their textures are read before it is shown.
var _waits_for_textures := false

## The menu's pipeline prewarm templates (`RENDER-43`, `RENDER-145`): the building shader's variants
## the shipped packs' building tiers draw with, on the tiers' vertex formats. A pack whose materials
## make another variant draws it cold once.
static func pipeline_prewarm_surfaces() -> Array:
	return _prewarm_pairs(false)

## The same as construction sites draw them, whose walls grow (`WindowMaterials.site_variant`).
static func pipeline_prewarm_sites() -> Array:
	return _prewarm_pairs(true)

# Per variant of the packs' building models: whether it has windows (their glass rectangles in
# CUSTOM0), a normal map, occlusion, vertex colours (`PAINTED` also draws them), two sides, and its
# transparency. The lots' lamps have a lens in place of the windows.
const PAINTED := 2
const PREWARM_LOOKS := [
	[true, true, true, 0, false, BaseMaterial3D.TRANSPARENCY_DISABLED],
	[false, true, true, 0, false, BaseMaterial3D.TRANSPARENCY_DISABLED],
	[true, true, true, 1, false, BaseMaterial3D.TRANSPARENCY_DISABLED],
	[true, false, false, 0, false, BaseMaterial3D.TRANSPARENCY_DISABLED],
	[false, false, false, 0, false, BaseMaterial3D.TRANSPARENCY_DISABLED],
	[false, false, false, 0, true, BaseMaterial3D.TRANSPARENCY_DISABLED],
	[false, false, false, 0, false, BaseMaterial3D.TRANSPARENCY_ALPHA_DEPTH_PRE_PASS],
	[false, false, false, 0, true, BaseMaterial3D.TRANSPARENCY_ALPHA_DEPTH_PRE_PASS],
	[false, false, true, 0, false, BaseMaterial3D.TRANSPARENCY_ALPHA_SCISSOR],
	[true, true, false, PAINTED, false, BaseMaterial3D.TRANSPARENCY_DISABLED],
	[false, false, false, 1, true, BaseMaterial3D.TRANSPARENCY_ALPHA_DEPTH_PRE_PASS],
]

static func _prewarm_pairs(on_site: bool) -> Array:
	var picture := PlaceholderTexture2D.new()
	var pairs := []
	for look: Array in PREWARM_LOOKS:
		var source := StandardMaterial3D.new()
		if look[0]:
			source.emission_enabled = true
			source.emission_texture = picture
		source.normal_enabled = look[1]
		source.ao_enabled = look[2]
		if look[4]:
			source.cull_mode = BaseMaterial3D.CULL_DISABLED
		source.transparency = look[5]
		var format := Mesh.ARRAY_FORMAT_NORMAL | Mesh.ARRAY_FORMAT_TANGENT | Mesh.ARRAY_FORMAT_TEX_UV
		if look[0]:
			format |= Mesh.ARRAY_FORMAT_CUSTOM0
		if look[3]:
			format |= Mesh.ARRAY_FORMAT_COLOR
		source.vertex_color_use_as_albedo = look[3] == PAINTED
		var materials := [WindowMaterials.create_building(source)]
		if pairs.is_empty():
			materials.append(WindowMaterials.create(source, false, WindowMaterials.DEFAULT_BRIGHTNESS, Vector2.ZERO, false, false,
				Vector2.ZERO, Vector2.ZERO, false, true))
		for material: ShaderMaterial in materials:
			pairs.append([PipelineTemplate.format_mesh(format),
				WindowMaterials.site_variant(material) if on_site else material])
	return pairs

func _enter_tree() -> void:
	# The buildings in view follow the camera Godot draws from: after every script moved it.
	if not RenderingServer.frame_pre_draw.is_connected(_before_draw):
		RenderingServer.frame_pre_draw.connect(_before_draw)

func _exit_tree() -> void:
	if RenderingServer.frame_pre_draw.is_connected(_before_draw):
		RenderingServer.frame_pre_draw.disconnect(_before_draw)

func _before_draw() -> void:
	var camera := get_viewport().get_camera_3d()
	if camera != null and is_instance_valid(simulation_node):
		simulation_node.draw_building_looks(camera)

func configure(simulation: Node, placeholder: Mesh) -> void:
	simulation_node = simulation
	_placeholder = placeholder
	var deserted := StandardMaterial3D.new()
	deserted.albedo_color = Color(0.45, 0.42, 0.38, 1.0)
	_deserted_material = WindowMaterials.create(deserted)
	quality = GameSettings.get_building_lod_quality()
	add_to_group("building_lod_renderers")
	if get_parent() and get_parent().get_parent():
		_sun = get_parent().get_parent().get_node_or_null("DirectionalLight3D") as DirectionalLight3D
	_link_scenarios()
	reload_resources()

# Hands Rust the world to draw the batches in and the water reflection's, once inside a world
# (a renderer configured outside the tree links on its first update).
func _link_scenarios() -> void:
	if _linked or not is_inside_tree():
		return
	_linked = true
	simulation_node.set_building_lod_scenario(get_world_3d().scenario)
	var reflection := get_tree().get_first_node_in_group("water_reflections")
	if reflection != null:
		_reflection_scenario = reflection.reflection_scenario()
	simulation_node.set_building_lod_reflection_scenario(_reflection_scenario)

## The water reflection's world (`water_reflection.gd`); an invalid RID when it goes away.
func set_reflection_scenario(scenario: RID) -> void:
	_reflection_scenario = scenario
	if simulation_node != null:
		simulation_node.set_building_lod_reflection_scenario(scenario)

func set_quality(value: int) -> void:
	quality = clampi(value, 0, 2)

func reload_resources() -> void:
	# The new catalogue frees Rust's batch slots first: a look's mesh freed while a slot's
	# MultiMesh still names it leaves each instance of the slot reading a freed mesh (`RENDER-39`).
	var description: Dictionary = simulation_node.get_building_lod_catalog()
	site_changes.clear()
	_looks.clear()
	meshes.clear()
	_source_parts.clear()
	_scheme_variants.clear()
	_scheme_stride = 1
	# A world load reads no pack file again, so the imported meshes stay (RENDER-96).
	var revision: int = simulation_node.asset_files_revision()
	if resources == null or revision != _imported_revision:
		if revision <= 0 or revision != _kept_revision:
			_kept = {"source_materials": {}, "mesh_looks": {}, "look_variants": {}, "panelled": {},
				"resources": BuildingMeshes.new()}
			_kept.resources.is_lazy = true
			_kept_revision = revision
		_source_materials = _kept.source_materials
		_mesh_looks = _kept.mesh_looks
		_look_variants = _kept.look_variants
		_panelled = _kept.panelled
		resources = _kept.resources
		_imported_revision = revision
	generation = int(description.generation)
	_waits_for_textures = true
	catalog = description.parts
	var availability: Array[PackedByteArray] = []
	var resource_bounds: Array[AABB] = []
	var models := PackedStringArray()
	for part: Dictionary in catalog:
		for tier in part.paths.size():
			models.append(KioskPeople.shell_path(part.asset_id, part.paths[tier], tier))
	resources.load_meshes(models)
	for part: Dictionary in catalog:
		var chain: Array[Mesh] = []
		var loaded := PackedByteArray()
		for path: String in part.paths:
			var tier := chain.size()
			var model := KioskPeople.shell_path(part.asset_id, path, tier)
			var mesh: Mesh = _placeholder if path.is_empty() else resources.load_mesh(model)
			if mesh != null:
				mesh = _converted(mesh, float(part.get("window_brightness", WindowMaterials.DEFAULT_BRIGHTNESS)),
					str(part.get("interior", "")), bool(part.get("lamp", false)))
				mesh = _with_panels(mesh, SolarPanels.poses(str(part.asset_id), path), tier)
			chain.append(mesh)
			loaded.append(1 if mesh != null else 0)
			if mesh == null:
				push_warning("Building LOD import failed; a valid tier will be retained: " + path)
		if not loaded.has(1):
			chain[0] = _placeholder
			loaded[0] = 1
		var first := loaded.find(1)
		_source_parts["%s|part:%d" % [part.asset_id, part.part_index]] = chain[first]
		var bounds := chain[first].get_aabb()
		for mesh: Mesh in chain:
			if mesh != null:
				bounds = bounds.merge(mesh.get_aabb())
		resource_bounds.append(bounds)
		meshes.append(chain)
		availability.append(loaded)
		_scheme_stride = maxi(_scheme_stride, part.get("schemes", []).size())
	if not simulation_node.configure_building_lod_resources(generation, availability, resource_bounds):
		push_error("Building LOD catalog changed during resource loading")

# Every building surface draws through the window shader, whose light() lets the clouds dim
# the sun; Godot's own materials offer no hook for that. The meshes are this renderer's own
# bakes, not shared imports, so their surfaces are converted in place, once per mesh, and no
# geometry is duplicated. The shader carries the asset's window brightness and rooms and whether the
# part is a lamp (`PARCEL-101`: its emission a street lamp's lens), and BuildingMeshes shares a mesh
# between assets that use the same model: another part reusing it with a different look gets its own
# converted copy, the only case that duplicates geometry.
func _converted(mesh: Mesh, window_brightness: float, interior: String, lamp := false) -> Mesh:
	var look := [window_brightness, interior, lamp]
	if not _source_materials.has(mesh):
		var originals: Array[BaseMaterial3D] = []
		for surface in mesh.get_surface_count():
			var source := mesh.surface_get_material(surface) as BaseMaterial3D
			originals.append(source)
			if source != null:
				mesh.surface_set_material(surface, _material(source, window_brightness, interior, lamp))
		_source_materials[mesh] = originals
		_mesh_looks[mesh] = look
		return mesh
	if _mesh_looks[mesh] == look:
		return mesh
	var key := [mesh, window_brightness, interior, lamp]
	if not _look_variants.has(key):
		var variant := mesh.duplicate() as Mesh
		var originals: Array = _source_materials[mesh]
		for surface in variant.get_surface_count():
			if originals[surface] != null:
				variant.surface_set_material(surface, _material(originals[surface], window_brightness, interior, lamp))
		_source_materials[variant] = originals
		_mesh_looks[variant] = look
		_look_variants[key] = variant
	return _look_variants[key]

# The window shader's material for one source material of a part: windows with rooms behind them, or
# a lamp's lens.
static func _material(source: BaseMaterial3D, window_brightness: float, interior: String, lamp: bool) -> ShaderMaterial:
	if lamp:
		return WindowMaterials.create(source, false, window_brightness, Vector2.ZERO, false, false, Vector2.ZERO,
			Vector2.ZERO, false, true)
	return WindowMaterials.create_building(source, window_brightness, false, interior)

# The mesh with solar panels on its roof, made once per mesh.
func _with_panels(mesh: Mesh, places: Array[Transform3D], tier: int) -> Mesh:
	if places.is_empty():
		return mesh
	if not _panelled.has(mesh):
		_panelled[mesh] = SolarPanels.add_to(mesh, places, tier)
		_source_materials[_panelled[mesh]] = _source_materials[mesh]
	return _panelled[mesh]

## Original GLB surface materials in the bake's traversal order.
func source_materials(mesh: Mesh) -> Array:
	var materials: Array = _source_materials.get(mesh, [])
	for material: Material in materials:
		PackTextures.want(material)
	return materials


func get_source_mesh(asset_id: String, part_index: int) -> Mesh:
	return _source_parts.get("%s|part:%d" % [asset_id, part_index])

func update(camera: Camera3D) -> bool:
	uploaded_bytes = 0
	evaluated_parts = 0
	queried_chunks = 0
	core_busy = false
	if not timing.is_empty():
		timing = {}
	PackTextures.pump()
	if camera == null:
		return false
	_link_scenarios()
	var viewport := camera.get_viewport()
	var render_size := Vector2(viewport.get_texture().get_size()) * viewport.scaling_3d_scale
	var camera_transform := camera.get_camera_transform()
	var shadow_direction := Vector3.UP
	var shadow_distance := 0.0
	if is_instance_valid(_sun) and _sun.shadow_enabled and _sun.visible:
		shadow_direction = _sun.global_basis.z
		shadow_distance = _sun.directional_shadow_max_distance
	# Motion vectors keep a buffer's previous upload: reused slots take fresh storage.
	var fresh := GameSettings.draws_motion_vectors(viewport)
	if fresh != _fresh:
		_fresh = fresh
		simulation_node.set_building_lod_fresh_buffers(fresh)
	var projection := camera.get_camera_projection()
	var frame: Dictionary = simulation_node.update_building_lods(
		generation, projection * Projection(camera_transform.affine_inverse()), projection,
		camera_transform, render_size, quality, shadow_direction, shadow_distance
	)
	if frame.get("reload", false):
		reload_resources()
		return false
	if frame.get("busy", true):
		core_busy = true
		return false
	# Absent in a frame that followed the camera without the core (`CODE-32`): the sites wait.
	site_generation = frame.get("site_generation", site_generation)
	if frame.has("sites"):
		site_changes.merge(frame.sites, true)
	evaluated_parts = int(frame.get("evaluated_parts", 0))
	queried_chunks = int(frame.get("queried_chunks", 0))
	# The timing lanes exist only while the perf channel is on (no dictionary a frame otherwise).
	if frame.has("update_us"):
		timing = {"prepare_us": frame.get("prepare_us", 0.0), "update_us": frame.get("update_us", 0.0),
			"publish_us": frame.get("publish_us", 0.0), "placing_us": frame.get("placing_us", 0.0),
			"evaluating_us": frame.get("evaluating_us", 0.0)}
	var missing: PackedInt32Array = frame.get("missing", PackedInt32Array())
	if missing.is_empty():
		uploaded_bytes = int(frame.get("uploaded_bytes", 0))
		return true
	# Groups seen for the first time: their looks, then the waiting frame, whole.
	for at in range(0, missing.size(), 4):
		_register_look(missing[at], missing[at + 1], missing[at + 2] == 1, missing[at + 3])
	if _waits_for_textures:
		_waits_for_textures = false
		PackTextures.finish()
	uploaded_bytes = maxi(0, simulation_node.publish_building_lods())
	return true

# The mesh and whole-instance override one group draws with, handed to Rust by RID.
func _register_look(part: int, lod: int, deserted: bool, scheme: int) -> void:
	var mesh: Mesh = meshes[part][lod]
	var override: Material = null
	if deserted:
		# One flat material replaces every surface, so a deserted group never needs a
		# scheme variant and keeps sharing the source mesh.
		override = _deserted_material
	else:
		var group := _scheme_group(part, lod, scheme)
		mesh = group["mesh"]
		override = group["override"]
	var blends := false
	if override != null:
		PackTextures.want(override)
		blends = WindowMaterials.blends(override)
	else:
		for surface in mesh.get_surface_count():
			var material := mesh.surface_get_material(surface)
			PackTextures.want(material)
			blends = blends or WindowMaterials.blends(material)
	_looks[Vector4i(part, lod, int(deserted), scheme)] = [mesh, override]
	simulation_node.register_building_lod_look(part, lod, deserted, scheme, mesh.get_rid(),
		override.get_rid() if override != null else RID(), blends)

## The mesh and override registered for a group (tests), or an empty array.
func look(part: int, lod: int, deserted: bool, scheme: int) -> Array:
	return _looks.get(Vector4i(part, lod, int(deserted), scheme), [])

## The drawn batches (`SimulationNode.get_building_lod_batches`): chunk, part, lod, deserted,
## scheme, count and the `MultiMesh` RID of each.
func drawn_batches() -> Array:
	return simulation_node.get_building_lod_batches()

## Mesh and whole-instance override that draw one catalog part, tier and scheme.
## Built once per triple and shared by every chunk that draws it.
##
## Godot exposes per-surface overrides on `MeshInstance3D` only, never on a MultiMesh, so a
## tier with one surface takes an instance override and keeps sharing the source mesh, while
## a multi-material tier needs its own mesh resource to leave untargeted surfaces authored.
## Only parts with scheme overrides pay for that duplicated geometry; window and cloud-shadow
## conversion is already on the shared mesh.
func _scheme_group(part: int, lod: int, scheme: int) -> Dictionary:
	var cache_key := Vector3i(part, lod, scheme)
	if _scheme_variants.has(cache_key):
		return _scheme_variants[cache_key]
	var mesh: Mesh = meshes[part][lod]
	var group := {"mesh": mesh, "override": null}
	var bindings := _scheme_bindings(part, lod, scheme)
	if mesh != null:
		var replacements: Array[Material] = []
		var replaced := 0
		var originals: Array = _source_materials.get(mesh, [])
		for surface in mesh.get_surface_count():
			var source: BaseMaterial3D = originals[surface] if surface < originals.size() else null
			var replacement: Material = null
			if source != null and bindings.has(source.resource_name):
				replacement = _material(SchemeMaterials.variant(source, bindings[source.resource_name]),
					float(catalog[part]["window_brightness"]), str(catalog[part].get("interior", "")),
					bool(catalog[part].get("lamp", false)))
			if replacement != null:
				replaced += 1
			replacements.append(replacement)
		if replaced == 1 and replacements.size() == 1:
			group["override"] = replacements[0]
		elif replaced > 0:
			var variant := mesh.duplicate() as ArrayMesh
			for surface in replacements.size():
				if replacements[surface] != null:
					variant.surface_set_material(surface, replacements[surface])
			group["mesh"] = variant
	_scheme_variants[cache_key] = group
	return group

## Resolve Rust's published scheme table into source material name to loaded textures.
## An unreadable texture drops its channel, leaving that channel's authored value in place.
func _scheme_bindings(part: int, lod: int, scheme: int) -> Dictionary:
	var schemes: Array = catalog[part].get("schemes", [])
	if scheme < 0 or scheme >= schemes.size():
		return {}
	var lods: Array = schemes[scheme].get("lods", [])
	if lod < 0 or lod >= lods.size():
		return {}
	var result: Dictionary = {}
	for binding: Dictionary in lods[lod]:
		var textures: Dictionary = {}
		for channel: String in MEANWHILE:
			if not binding.has(channel):
				continue
			var texture: Texture2D = resources.load_texture(str(binding[channel]),
				BuildingMeshes.SCHEME_ROLES[channel], MEANWHILE[channel])
			if texture != null:
				textures[channel] = texture
		if not textures.is_empty():
			result[str(binding.material)] = textures
	return result

func site_mesh(key: Vector3i) -> Mesh:
	var group := _scheme_group(key.x, key.y, key.z)
	var mesh := group.mesh.duplicate() as ArrayMesh
	for i in mesh.get_surface_count():
		var material: Material = group.override if group.override != null else mesh.surface_get_material(i)
		if material is ShaderMaterial:
			mesh.surface_set_material(i, WindowMaterials.site_variant(material))
		else:
			var base := material as BaseMaterial3D
			if base == null:
				base = StandardMaterial3D.new()
			mesh.surface_set_material(i, WindowMaterials.site_variant(WindowMaterials.create_building(base)))
	return mesh
