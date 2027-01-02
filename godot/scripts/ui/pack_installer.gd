# SPDX-License-Identifier: GPL-3.0-or-later

## What the two ways to install a pack share: `Import pack…` (pack_import.gd, `TOOLS-10`) and the
## game's own downloads (pack_download.gd, `TOOLS-85`). Rust verifies, stages and installs a share
## archive; this script moves a replaced copy to the system Trash first.
extends RefCounted

const BackgroundTask = preload("res://scripts/core/background_task.gd")

const MODS := "user://mods"
const BUNDLED := "res://bootstrap/mods"

## `replaced` is false for a pack that was not installed before.
signal installed(pack_id: String, replaced: bool)

var host: Node
## Replaceable for tests: the isolated profile must not reach the desktop Trash.
var trash_operation: Callable = OS.move_to_trash
## Returns true while `pack_id` is loaded by a running city, which must not be replaced.
var pack_in_use: Callable = func(_pack_id: String) -> bool: return false

func _init(owner: Node) -> void:
	host = owner

## `AssetAuthoringFiles.stage_import` of `archive` against `expected`, to call on a worker thread.
func stage_work(archive: String, expected: String) -> Callable:
	var mods := ProjectSettings.globalize_path(MODS)
	var bundled := DirAccess.get_directories_at(BUNDLED)
	return func() -> Dictionary: return AssetAuthoringFiles.stage_import(mods, archive, expected, bundled)

## Puts the `staged` pack into the mods folder, an installed copy going to the Trash first.
## Returns why it did not, or "" on success. The staging folder is gone afterwards, unless the
## Trash failed: then nothing has changed and the caller discards it.
func install(staged: Dictionary) -> String:
	var pack_id := str(staged.pack_id)
	var replacing := str(staged.installed) == "different"
	if replacing:
		var error: int = trash_operation.call(ProjectSettings.globalize_path(MODS).path_join(pack_id))
		if error != OK:
			return "Could not move the installed %s to Trash (%s). Nothing was changed." % [pack_id, error_string(error)]
	var result := AssetAuthoringFiles.commit_import(ProjectSettings.globalize_path(MODS), staged.staging)
	staged.staging = ""
	if result.has("error"):
		return "Install failed: %s%s" % [result.error, "\nThe previous copy is in the system Trash." if replacing else ""]
	return ""

## Removes a staged pack that will not be installed; nothing for an empty `staging`.
func discard(staging: String) -> void:
	if staging.is_empty(): return
	var error := AssetAuthoringFiles.discard_import(ProjectSettings.globalize_path(MODS), staging)
	if not error.is_empty(): push_warning("Could not remove import staging folder: " + error)
