# SPDX-License-Identifier: GPL-3.0-or-later

## The pack folder tests load when they need a test building pack beside a bundled pack.
##
## `load_asset_packs` reads one folder, and the test packs (res://tests/mods) and the bundled packs
## (res://bootstrap/mods) live apart, so this copies the city packs (res://tests/city_packs.txt,
## `TOOLS-57`) into the test profile's user:// once: named packs only, never the whole test folder.
## The frozen test pack (`kuopio-test`, TP2) is linked there, not copied: its models are 90 MiB,
## and the tests only read it.
extends RefCounted

const UserDataBootstrap = preload("res://scripts/core/user_data_bootstrap.gd")
const ROOT := "user://test-packs"
const CITY_PACKS := "res://tests/city_packs.txt"
const FROZEN_PACK := "res://tests/mods/kuopio-test"

static func mods_root() -> String:
	for line: String in FileAccess.get_file_as_string(CITY_PACKS).split("\n"):
		var folder := line.strip_edges()
		if folder.is_empty() or folder.begins_with("#"):
			continue
		var target := ROOT.path_join(folder.get_file())
		if not UserDataBootstrap._target_exists(target):
			UserDataBootstrap._copy_dir("res://".path_join(folder), target)
	var root := ProjectSettings.globalize_path(ROOT)
	var frozen := root.path_join(FROZEN_PACK.get_file())
	if not DirAccess.dir_exists_absolute(frozen):
		DirAccess.make_dir_recursive_absolute(root)
		var error := DirAccess.open(root).create_link(ProjectSettings.globalize_path(FROZEN_PACK), frozen)
		if error != OK:
			push_error("Could not link the frozen test pack into '%s' (error %d)." % [root, error])
	return root
