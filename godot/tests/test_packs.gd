# SPDX-License-Identifier: GPL-3.0-or-later

## The pack folder tests load when they need the test building pack beside a bundled pack.
##
## `load_asset_packs` reads one folder, and the test pack (res://tests/mods) and the bundled packs
## (res://bootstrap/mods) live apart, so this copies the city packs (res://tests/city_packs.txt,
## `TOOLS-57`) into the test profile's user:// once: named packs only, never the whole test folder,
## which also holds the frozen test pack's models.
extends RefCounted

const UserDataBootstrap = preload("res://scripts/core/user_data_bootstrap.gd")
const ROOT := "user://test-packs"
const CITY_PACKS := "res://tests/city_packs.txt"

static func mods_root() -> String:
	for line: String in FileAccess.get_file_as_string(CITY_PACKS).split("\n"):
		var folder := line.strip_edges()
		if folder.is_empty() or folder.begins_with("#"):
			continue
		var target := ROOT.path_join(folder.get_file())
		if not UserDataBootstrap._target_exists(target):
			UserDataBootstrap._copy_dir("res://".path_join(folder), target)
	return ProjectSettings.globalize_path(ROOT)
