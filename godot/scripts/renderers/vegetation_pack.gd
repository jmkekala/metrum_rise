# SPDX-License-Identifier: GPL-3.0-or-later

## The vegetation pack the renderers draw from (`VEG-54`, docs/terrain.md#vegetation-packs--veg-54).
##
## Resolves one pack folder, once: METRUM_VEGETATION_PACK when the environment names one,
## otherwise the installed pack (user://mods/) of the quality chosen in Options, otherwise any
## installed one, high quality first. Rust reads and checks the manifests
## (AssetAuthoringFiles.vegetation_packs); this script loads the pack's files at run time, as the
## building packs' are: GLB through GLTFDocument, DDS through load() on the absolute path, PNG
## through Image. Each file loads once; the callers cache what they build from it.
extends RefCounted

const GameSettings := preload("res://scripts/core/game_settings.gd")

const MODS_DIR := "user://mods/"
const ENV_PACK := "METRUM_VEGETATION_PACK"

static var _resolved := false
# Absolute pack folder with a trailing slash; empty when no pack is drawn.
static var _root := ""
static var _refusal := ""
static var _quality := ""

## Whether a vegetation pack is drawn. Without one the plants are still placed, but none
## is drawn.
static func available() -> bool:
	_resolve()
	return not _root.is_empty()

## One plain line on why no pack is drawn; empty when one is.
static func refusal() -> String:
	_resolve()
	return _refusal

## The drawn pack's quality ("high" or "standard"); empty without a pack.
static func quality() -> String:
	_resolve()
	return _quality

## Absolute path of a file of the drawn pack, from its path relative to the pack's
## `vegetation/` folder.
static func path(relative: String) -> String:
	_resolve()
	return _root + "vegetation/" + relative

## `path` as the same file in any copy of the pack: "pack://" and its path relative to the
## `vegetation/` folder, for a file of the drawn pack; any other path unchanged. The impostor
## bake's source digest names textures this way, so it holds wherever the pack is installed.
static func portable(file: String) -> String:
	var folder := path("")
	return "pack://" + file.trim_prefix(folder) if available() and file.begins_with(folder) else file

## The mesh of the first MeshInstance3D in a GLB of the pack. O(file) parse, startup only.
static func mesh(relative: String) -> Mesh:
	var document := GLTFDocument.new()
	var state := GLTFState.new()
	var error := document.append_from_file(path(relative), state)
	assert(error == OK, "Cannot read vegetation model %s" % relative)
	var scene := document.generate_scene(state)
	var found: Mesh = (scene.find_children("*", "MeshInstance3D", true, false)[0] as MeshInstance3D).mesh
	scene.free()
	return found

## A texture of the pack as its file stores it: a DDS keeps its mipmaps and format, a PNG
## loads without mipmaps (TreeSpecies._mipmapped adds them where a texture needs them).
static func texture(relative: String) -> Texture2D:
	var file := path(relative)
	if relative.get_extension() == "dds":
		return load(file)
	var image := Image.load_from_file(file)
	assert(image != null, "Cannot read vegetation texture %s" % relative)
	return ImageTexture.create_from_image(image)

## A JSON file of the pack, parsed.
static func json(relative: String) -> Variant:
	return JSON.parse_string(FileAccess.get_file_as_string(path(relative)))

static func _resolve() -> void:
	if _resolved:
		return
	_resolved = true
	var named := OS.get_environment(ENV_PACK)
	if not named.is_empty():
		_take(AssetAuthoringFiles.vegetation_pack_at(named))
		return
	var packs: Array[Dictionary] = AssetAuthoringFiles.vegetation_packs(MODS_DIR)
	var readable := packs.filter(func(entry: Dictionary) -> bool: return not entry.has("error"))
	if readable.is_empty():
		_refusal = "No vegetation pack: trees and the forest floor are not drawn" \
			if packs.is_empty() else "Vegetation pack %s cannot be read: %s" \
			% [packs[0].path.get_file(), packs[0].error]
		return
	var order: Array = GameSettings.VEGETATION_QUALITY_CHOICES.duplicate()
	order.push_front(GameSettings.get_vegetation_quality())
	for wanted in order:
		for entry: Dictionary in readable:
			if entry.quality == wanted:
				_take(entry)
				return

static func _take(entry: Dictionary) -> void:
	if entry.has("error"):
		_refusal = "Vegetation pack %s cannot be read: %s" % [entry.path, entry.error]
		return
	_root = String(entry.path).trim_suffix("/") + "/"
	_quality = entry.quality
