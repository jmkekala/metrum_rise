# SPDX-License-Identifier: GPL-3.0-or-later

## Check every imported texture on the frozen buildings and the parking pack's embedded maps.
extends SceneTree

const BuildingMeshes := preload("res://scripts/renderers/building_meshes.gd")
const UserDataBootstrap := preload("res://scripts/core/user_data_bootstrap.gd")
const WindowMaterials := preload("res://scripts/renderers/window_materials.gd")

var _failures := 0


func _expect(ok: bool, message: String) -> void:
	if not ok:
		_failures += 1
		push_error(message)


func _initialize() -> void:
	_check_pack("res://tests/mods/kuopio-test", 196, 1120, 191)
	_check_pack("res://bootstrap/mods/parking", 6, 18, 12)
	_check_glass_share()
	print("building_textures_test: %s" % ("PASS" if _failures == 0 else "FAIL"))
	quit(1 if _failures else 0)


func _check_pack(pack: String, model_count: int, bindings: int, textures: int) -> void:
	# As in a player's pack, the model reads raw PNGs without the project's keep records.
	var folder := OS.get_user_data_dir().path_join("texture-test").path_join(pack.get_file())
	_expect(UserDataBootstrap._copy_dir(pack.path_join("assets"), folder), "Copy " + pack)
	var resources := BuildingMeshes.new()
	var models: Array[Mesh] = []
	var started := Time.get_ticks_msec()
	for asset in DirAccess.get_directories_at(folder):
		var dir := folder.path_join(asset)
		for file in DirAccess.get_files_at(dir):
			if file.ends_with(".glb"):
				var mesh := resources.load_mesh(dir.path_join(file))
				_expect(mesh != null, "Import " + file)
				if mesh != null:
					models.append(mesh)
	var elapsed := Time.get_ticks_msec() - started
	var seen := {}
	var bytes := 0
	var mipmapped := 0
	var slots := 0
	for mesh in models:
		for surface in mesh.get_surface_count():
			var material := mesh.surface_get_material(surface) as BaseMaterial3D
			if material == null:
				continue
			for slot in BaseMaterial3D.TEXTURE_MAX:
				var texture := material.get_texture(slot)
				if texture == null:
					continue
				slots += 1
				if seen.has(texture):
					continue
				seen[texture] = true
				var image := texture.get_image()
				bytes += image.get_data_size()
				if image.has_mipmaps():
					mipmapped += 1
	_expect(not seen.is_empty(), "No maps imported for " + pack)
	_expect(models.size() == model_count and slots == bindings, "All models and maps retained in " + pack)
	_expect(seen.size() == textures, "One texture per file or embedded image in " + pack)
	_expect(mipmapped == seen.size(), "Missing mipmaps in " + pack)
	if pack.ends_with("kuopio-test"):
		_check_house(resources, folder)
	print("%s: %d models in %d ms, %d bindings, %d textures, %d bytes, %d mipmapped" % [
		pack.get_file(), models.size(), elapsed, slots, seen.size(), bytes, mipmapped])


func _check_house(resources: BuildingMeshes, folder: String) -> void:
	var prefix := folder.path_join("building.residential.house_1/rintamamiestalo_balcony_")
	var near := resources.load_mesh(prefix + "lod0.glb").surface_get_material(0) as BaseMaterial3D
	var far := resources.load_mesh(prefix + "lod1.glb").surface_get_material(0) as BaseMaterial3D
	_expect(near.albedo_texture == resources.load_texture(prefix + "albedo_red.png"), "Scheme reuses imported albedo")
	_expect(near.normal_texture == far.normal_texture, "Tiers share the normal map")
	_expect(near.emission_texture == far.emission_texture
		and near.emission_texture == resources.load_texture(prefix + "emission.png", BuildingMeshes.TextureRole.EMISSION),
		"Tiers and schemes share the prepared emission map")
	var expected := Image.load_from_file(prefix + "normal.png")
	expected.generate_mipmaps(true)
	_expect(near.normal_texture.get_image().get_data() == expected.get_data(), "Renormalised normal mip chain")


func _check_glass_share() -> void:
	var rgba := PackedByteArray([255, 255, 255, 7, 32, 32, 32, 23, 0, 96, 255, 41, 0, 0, 0, 255])
	var image := Image.create_from_data(2, 2, false, Image.FORMAT_RGBA8, rgba)
	var path := "user://texture-test/glass.png"
	_expect(image.save_png(path) == OK, "Write the shared albedo and emission fixture")
	var resources := BuildingMeshes.new()
	var mask := resources.load_texture(path, BuildingMeshes.TextureRole.EMISSION)
	var albedo := resources.load_texture(path)
	_expect(mask != null and albedo != null and mask != albedo, "Emission has its own texture for the same file")
	if mask == null or albedo == null:
		return
	var encoded := mask.get_image()
	var data := encoded.get_data()
	_expect(encoded.get_format() == Image.FORMAT_RGBA8 and data.slice(0, 16) ==
		PackedByteArray([255, 255, 255, 255, 32, 32, 32, 74, 0, 96, 255, 0, 0, 0, 0, 0]),
		"Base level retains RGB and stores glass coverage in alpha")
	_expect(albedo.get_image().get_data().slice(0, 16) == rgba, "Albedo retains the authored alpha")
	_expect(encoded.get_mipmap_count() == 1 and absi(data[19] - 82) <= 1,
		"The 1×1 level averages the four base-level glass shares")
	var unmasked := WindowMaterials.create_building(StandardMaterial3D.new())
	_expect(not unmasked.shader.code.contains("#define WINDOW_ROOMS"),
		"An unbound black mask cannot enable glass")
	for transparency: int in [BaseMaterial3D.TRANSPARENCY_DISABLED, BaseMaterial3D.TRANSPARENCY_ALPHA,
			BaseMaterial3D.TRANSPARENCY_ALPHA_SCISSOR, BaseMaterial3D.TRANSPARENCY_ALPHA_HASH,
			BaseMaterial3D.TRANSPARENCY_ALPHA_DEPTH_PRE_PASS]:
		var source := StandardMaterial3D.new()
		source.transparency = transparency
		var see_through := transparency in [BaseMaterial3D.TRANSPARENCY_ALPHA, BaseMaterial3D.TRANSPARENCY_ALPHA_DEPTH_PRE_PASS]
		_expect(WindowMaterials.blends(WindowMaterials.create_building(source)) == see_through
			and WindowMaterials.blends(source) == see_through, "See-through glass is told from a cut-out edge")
