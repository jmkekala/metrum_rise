# SPDX-License-Identifier: GPL-3.0-or-later

## The real asset editor's Validate & export over named assets (`TOOLS-54`, docs/agent_tools.md
## "editor"), launched only by `tools/game.py editor` in an isolated profile holding a copy of the
## packs, with `-- --asset-editor`. METRUM_EDITOR_JOB (JSON) names the assets (`ids`, each
## `pack:asset_id`), the output folder (`out`) and whether to export (`export`). Each asset is
## opened as the asset browser opens it, validated (the issue list Validate & export shows), and
## with `export` published through the session's own Validate & export (`publish`), which writes
## into the profile's pack copy. <out>/<asset_id>.json holds the issues, warnings, the access
## list's notes and rejections, the parts' imported boxes and whether it exported; the tool
## compares the written files.
extends SceneTree

const EditorScene = preload("res://scenes/AssetEditor.tscn")

func _initialize() -> void:
	call_deferred("_run")

func _run() -> void:
	var parsed = JSON.parse_string(FileAccess.get_file_as_string(OS.get_environment("METRUM_EDITOR_JOB")))
	if not parsed is Dictionary:
		push_error("EDITOR: no job file in METRUM_EDITOR_JOB")
		quit(2)
		return
	var job: Dictionary = parsed
	var out := str(job["out"])
	DirAccess.make_dir_recursive_absolute(out)
	var editor: Node = EditorScene.instantiate()
	root.add_child(editor)
	for frame in 60:
		await process_frame
		if editor._session.ready:
			break
	var failed: bool = not editor._session.ready
	for id: String in job.get("ids", []):
		var report: Dictionary = await _check(editor, id, bool(job.get("export", false)))
		failed = failed or not report["opened"]
		var file := FileAccess.open(out.path_join(id.split(":")[-1] + ".json"), FileAccess.WRITE)
		file.store_string(JSON.stringify(report, " ", true))
		file.close()
		print("EDITOR %s opened %s issues %d warnings %d exported %s" % [id, report["opened"],
			report["issues"].size(), report["warnings"].size(), report["exported"]])
	editor.queue_free()
	await process_frame
	quit(1 if failed else 0)

func _check(editor: Node, id: String, export: bool) -> Dictionary:
	var session = editor._session
	editor._load_asset_manifest(id)
	for frame in 4:
		await process_frame
	var document_id := str(session.document.snapshot().get("params", {}).get("asset_id", "")) if session.has_document else ""
	# The editor keeps an edited document open on the next load (its unsaved-changes guard).
	var opened := document_id == id.split(":")[-1]
	var report := {"v": 1, "id": id, "document": document_id, "opened": opened, "issues": [], "warnings": [],
		"access_list": [], "exported": false, "export_result": ""}
	if not opened:
		return report
	session.validate()
	# Each part's box as the editor imported its model (six floats a part), for the bounds check.
	report["bounds"] = Array(session.part_bounds())
	report["issues"] = session._issues.duplicate(true)
	report["warnings"] = session._warnings.duplicate(true)
	for index in editor._site_anchors_data.size():
		var note: String = editor._preview.parking_note(index)
		var rejection: String = editor._preview.parking_rejection(index)
		if not note.is_empty() or not rejection.is_empty():
			report["access_list"].append({"anchor": index, "note": note, "rejection": rejection})
	if export:
		session.publish()
		for frame in 2:
			await process_frame
		report["export_result"] = str(editor._view.export_result.text)
		report["exported"] = report["export_result"].begins_with("Exported")
	return report
