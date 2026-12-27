# SPDX-License-Identifier: GPL-3.0-or-later

## The industrial plots' steel fences (`PARCEL-13` round P13w, docs/parcels.md 21.32): a thin
## bridge. Rust plans each fence, lays its rows by 512 m chunk (`SimulationNode.get_lot_fences`)
## and draws them through the stream node's fence layer (the pieces' tier buckets, the near tiers'
## cells, the batches' ranges); this node loads the family's pieces once, from the catalogue Rust
## gives (`get_lot_fence_catalogue`: every tier's model through the building meshes' loader, each
## variant's albedo beside it), builds their materials through `WindowMaterials.create` with each
## tier's band of camera distance and the chain link's cutout facts, registers them by RID, and
## hands changed chunks over, one question a frame. The houses' yard props (round P13x, 21.33) are
## pieces of the same catalogue (codes from 16, each with its own far cut, `end`), drawn alike, and so
## are the grave rows of cemeteries (`PARCEL-98`, codes from 512). A
## prop with a `lamp` (`PARCEL-94`) draws its emission mask as a street lamp's lens, and the street
## lights take its heads from the same changed chunks (`street_lights.gd`): no call a frame. The
## lamps of the buildings' own yard prop parts (`PARCEL-101`, codes from 1024) come the same way, as
## pieces without a model: `building_lods.gd` draws those.
## `parked_cars.gd` makes it only while a fence family or a yard prop is registered: without
## either there is no node and no call.
extends Node3D

const BuildingMeshes := preload("res://scripts/renderers/building_meshes.gd")
const WindowMaterials := preload("res://scripts/renderers/window_materials.gd")
const StreetLights := preload("res://scripts/renderers/street_lights.gd")

## The registry revision of the catalogue the meshes were loaded from.
var catalogue_revision := -1
var simulation_node: Node
var _stream: Node
var _resources := BuildingMeshes.new()
# Every registered mesh, kept so its RID stays valid while Rust draws it.
var _meshes: Array[Mesh] = []
# The scene's street lights while the catalogue holds a lamp, else null.
var _lamps: Node = null
var _epoch := -1
var _revision := 0

## Loads the pieces of `catalogue` (`SimulationNode.get_lot_fence_catalogue`) and registers
## each tier of each variant with `stream`. Returns how many meshes were registered.
func configure(simulation: Node, stream: Node, catalogue: Dictionary) -> int:
	simulation_node = simulation
	_stream = stream
	catalogue_revision = int(catalogue.get("revision", -1))
	var codes := PackedInt32Array()
	var lamps := PackedFloat32Array()
	for piece: Dictionary in catalogue.get("pieces", []):
		_register_piece(piece)
		if not (piece["lamp"] as PackedFloat32Array).is_empty():
			codes.append(int(piece["code"]))
			lamps.append_array(piece["lamp"])
	_lamps = get_tree().get_first_node_in_group(StreetLights.GROUP) if is_inside_tree() and not codes.is_empty() else null
	if _lamps != null:
		_lamps.set_lot_lamps(codes, lamps)
	return _meshes.size()

# A piece's tiers, each in every variant. A tier's band runs from its start to the next tier's
# (the last to the draw distance); a tier whose model cannot be read is left out, its band
# drawing nothing.
func _register_piece(piece: Dictionary) -> void:
	var lods: PackedStringArray = piece["lods"]
	var starts: PackedFloat32Array = piece["starts"]
	var variants: PackedStringArray = piece["variants"]
	var cutout: PackedFloat32Array = piece["cutout"]
	var door := Vector2(cutout[0], cutout[1]) if cutout.size() >= 2 else Vector2.ZERO
	var lamp := not (piece["lamp"] as PackedFloat32Array).is_empty()
	for tier in mini(lods.size(), starts.size()):
		var source := _resources.load_mesh(lods[tier])
		if source == null:
			push_warning("Fence tier could not be read: " + lods[tier])
			continue
		var band := Vector2(starts[tier], starts[tier + 1] if tier + 1 < starts.size() else float(piece["end"]))
		# The authored materials, read before the default variant draws through the loaded mesh.
		var originals: Array[BaseMaterial3D] = []
		for surface in source.get_surface_count():
			originals.append(source.surface_get_material(surface) as BaseMaterial3D)
		for variant in range(maxi(1, variants.size()) - 1, -1, -1):
			var mesh := _variant(source, originals, piece["dir"], variants, variant, band, door, lamp)
			_meshes.append(mesh)
			_stream.register_lot_fence_mesh(int(piece["code"]), variant, tier, lods.size(), mesh.get_rid(),
				mesh.get_aabb(), band.x, band.y)

# The tier's mesh in `variant`: the default draws the loaded mesh (made last, after the copies),
# every other a copy whose
# surfaces take the variant's albedo (`<material>_albedo_<variant>.png` beside the asset, as the
# models ship them). Every surface draws through the window shader with the tier's band, and a
# cutout surface with the chain link's facts.
func _variant(source: ArrayMesh, originals: Array[BaseMaterial3D], dir: String, variants: PackedStringArray,
		variant: int, band: Vector2, door: Vector2, lamp: bool) -> ArrayMesh:
	var mesh := source if variant == 0 else source.duplicate() as ArrayMesh
	for surface in mesh.get_surface_count():
		var material := originals[surface]
		if material == null:
			continue
		if variant > 0:
			var path := dir.path_join("%s_albedo_%s.png" % [material.resource_name, variants[variant]])
			var texture := _resources.load_texture(path) if FileAccess.file_exists(path) else null
			if texture != null:
				material = material.duplicate() as BaseMaterial3D
				material.albedo_texture = texture
		material = mipmapped(material)
		mesh.surface_set_material(surface, WindowMaterials.create(material, false,
			WindowMaterials.DEFAULT_BRIGHTNESS, Vector2.ZERO, false, false, band, door, false, lamp))
	return mesh

## `material` with its maps mipmapped: a model's textures read from a pack's files come without
## mipmaps, and the chain link's far rule (and every distant pixel) needs the filtered alpha the
## mip chain carries. A copy when any map had none; the same material otherwise. Once a tier.
static func mipmapped(material: BaseMaterial3D) -> BaseMaterial3D:
	var out := material
	for slot in ["albedo_texture", "normal_texture", "orm_texture", "roughness_texture", "metallic_texture", "ao_texture", "emission_texture"]:
		if not slot in material:
			continue
		var texture := material.get(slot) as Texture2D
		if texture == null:
			continue
		var image := texture.get_image()
		if image == null or image.has_mipmaps():
			continue
		image = image.duplicate() as Image
		if image.is_compressed():
			continue
		image.generate_mipmaps()
		if out == material:
			out = material.duplicate() as BaseMaterial3D
		out.set(slot, ImageTexture.create_from_image(image))
	return out

func _process(_delta: float) -> void:
	var payload: Dictionary = simulation_node.get_lot_fences(_epoch, _revision)
	if payload.is_empty():
		return
	if _lamps != null:
		_lamps.apply_lot_rows(payload)
	# A refused chunk leaves the held revision as it was, so the same changes come again.
	if _stream.apply_lot_fences(payload):
		_epoch = payload["epoch"]
		_revision = payload["revision"]

## Asks for every chunk again (the parked slots were cleared for another world).
func reset_epoch() -> void:
	_epoch = -1

func _exit_tree() -> void:
	# The slots and their meshes go with the node that holds the meshes.
	if _stream != null:
		_stream.clear_lot_fences()
	if is_instance_valid(_lamps):
		_lamps.set_lot_lamps(PackedInt32Array(), PackedFloat32Array())
