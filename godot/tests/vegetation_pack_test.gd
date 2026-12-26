# SPDX-License-Identifier: GPL-3.0-or-later

## Which vegetation pack is drawn (`VEG-54`): the folder the environment names, then an installed
## pack, then the one shipped with the game. The packs are small stand-ins without art.
extends SceneTree

const VegetationPack := preload("res://scripts/renderers/vegetation_pack.gd")
const ROOT := "user://vegetation_pack_test/"

var _failures := 0

func _initialize() -> void:
	_pack("shipped/vegetation-high", "high")
	_pack("both/vegetation-high", "high")
	_pack("both/vegetation-standard", "standard")
	_pack("standard/vegetation-standard", "standard")
	_pack("broken/vegetation-high", "high", 999)
	_pack("named", "standard")

	_finds("", "none", "shipped", "high", "shipped/vegetation-high")
	_finds("", "none", "shipped", "standard", "shipped/vegetation-high")
	_finds("", "both", "shipped", "standard", "both/vegetation-standard")
	_finds("", "both", "shipped", "high", "both/vegetation-high")
	# An installed pack of the other quality still wins over the shipped one.
	_finds("", "standard", "shipped", "high", "standard/vegetation-standard")
	_finds("", "broken", "shipped", "high", "shipped/vegetation-high")
	_finds("named", "both", "shipped", "high", "named")
	_expect(VegetationPack.find("", ROOT + "none", ROOT + "none", "high").is_empty(), "no pack anywhere")
	_expect(VegetationPack.find("", ROOT + "broken", ROOT + "none", "high").has("error"),
		"a refused pack is reported when no other is readable")
	_expect(VegetationPack.find(ROOT + "none", ROOT + "both", ROOT + "shipped", "high").has("error"),
		"a named folder without a pack is refused, not replaced")

	_expect(VegetationPack.shipped_dir("/games/MetrumRise/MetrumRise.x86_64", false)
		== "/games/MetrumRise/packs", "beside the executable")
	_expect(VegetationPack.shipped_dir("/Applications/Metrum Rise.app/Contents/MacOS/Metrum Rise", true)
		== "/Applications/Metrum Rise.app/Contents/Resources/packs", "in the bundle's Resources")

	if _failures > 0:
		push_error("vegetation_pack_test: %d failures" % _failures)
		quit(1)
		return
	print("vegetation_pack_test: ok")
	quit(0)

func _pack(folder: String, quality: String, format := 1) -> void:
	var root := ROOT + folder
	_write(root + "/pack.toml", ("pack_id = \"%s\"\nschema_version = 1\ndisplay_name = \"Test\"\n"
		+ "version = \"0.1.0\"\nauthor = \"Test\"\nlicense = \"CC-BY-4.0\"\n") % folder.get_file())
	_write(root + "/vegetation.toml", "format = %d\nquality = \"%s\"\n" % [format, quality])
	for file in ["trees/trees.json", "landscape/landscape.json", "understory/understory.json",
			"impostors/tree_impostors.json"]:
		_write(root + "/vegetation/" + file, "{}")

func _write(path: String, text: String) -> void:
	DirAccess.make_dir_recursive_absolute(path.get_base_dir())
	FileAccess.open(path, FileAccess.WRITE).store_string(text)

func _finds(named: String, mods: String, shipped: String, wanted: String, expected: String) -> void:
	var entry := VegetationPack.find("" if named.is_empty() else ROOT + named, ROOT + mods,
		ROOT + shipped, wanted)
	_expect(not entry.has("error") and entry.get("path", "") == ProjectSettings.globalize_path(ROOT + expected),
		"%s from named '%s', mods %s, wanted %s: got %s" % [expected, named, mods, wanted, entry])

func _expect(ok: bool, what: String) -> void:
	if not ok:
		_failures += 1
		printerr("FAIL vegetation_pack_test: ", what)
