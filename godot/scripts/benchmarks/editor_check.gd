# SPDX-License-Identifier: GPL-3.0-or-later

## The real asset editor's Validate & export over named assets (`TOOLS-54`, docs/agent_tools.md
## "editor"), launched only by `tools/game.py editor` in an isolated profile holding a copy of the
## packs, with `-- --asset-editor`. METRUM_EDITOR_JOB (JSON) names the assets (`ids`, each
## `pack:asset_id`), the output folder (`out`) and whether to export (`export`). Each asset is
## opened as the asset browser opens it, validated (the issue list Validate & export shows), and
## with `export` published through the session's own Validate & export (`publish`), which writes
## into the profile's pack copy. <out>/<asset_id>.json holds the issues, warnings, the access
## list's notes and rejections, the parts' imported boxes and whether it exported; the tool
## compares the written files. With `thumbnail` (`TOOLS-53`, a rendered launch), each asset's
## thumbnail is captured first as an author captures it: every mesh part framed as Frame selection
## frames them (`frame` "model", the default), or Frame entire asset (`frame` "site"), then the Overview's "Capture
## thumbnail from preview…" and the framing's "Take snapshot" buttons. The capture frame itself,
## cropped and resized as the capture does, is kept losslessly as <out>/<asset_id>.render.png
## and encoded as the capture encodes it as <out>/<asset_id>.render.webp, to compare with the
## editor's published `thumbnail.webp`.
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
		var report: Dictionary = await _check(editor, id, bool(job.get("export", false)),
			str(job.get("frame", "")) if job.get("thumbnail", false) else "", out)
		failed = failed or not report["opened"]
		var file := FileAccess.open(out.path_join(id.split(":")[-1] + ".json"), FileAccess.WRITE)
		file.store_string(JSON.stringify(report, " ", true))
		file.close()
		print("EDITOR %s opened %s issues %d warnings %d exported %s" % [id, report["opened"],
			report["issues"].size(), report["warnings"].size(), report["exported"]])
	editor.queue_free()
	await process_frame
	quit(1 if failed else 0)

func _check(editor: Node, id: String, export: bool, framing: String, out: String) -> Dictionary:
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
	if not framing.is_empty():
		report["thumbnail"] = await _capture(editor, framing, out.path_join(id.split(":")[-1] + ".render"))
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

# The author's capture: the camera framed, the Overview's capture button (framing mode), then
# the framing's "Take snapshot". The frame the capture reads is grabbed too, cropped to the
# capture's region and resized as the capture resizes it, and saved to `render` .png and .webp.
func _capture(editor: Node, framing: String, render: String) -> Dictionary:
	var session = editor._session
	var before := str(session.document.snapshot().get("thumbnail_source", ""))
	if framing == "site":
		editor._menus.actions.frame_all()
	else:
		var parts: Array[Dictionary] = []
		for index in editor._parts.size():
			parts.append({"kind": "mesh", "index": index})
		editor._menus.actions.frame(parts)
	# Let the preview settle at the framed camera (model and textures loaded, LOD chosen).
	for frame in 30:
		await process_frame
	_button(editor, "Capture thumbnail from preview…").pressed.emit()
	await process_frame
	var grabbed := {}
	RenderingServer.frame_post_draw.connect(func():
		grabbed["image"] = editor.get_viewport().get_texture().get_image(), CONNECT_ONE_SHOT)
	var region: Rect2i = session.thumbnails._capture_region()
	_button(session.thumbnails._actions, "Take snapshot").pressed.emit()
	var source := before
	for frame in 30:
		await process_frame
		source = str(session.document.snapshot().get("thumbnail_source", ""))
		if source != before:
			break
	var result := {"captured": source != before, "source": source, "status": str(editor._view.status.text),
		"region": [region.position.x, region.position.y, region.size.x, region.size.y]}
	var image: Image = grabbed.get("image")
	if image != null:
		image = image.get_region(region.intersection(Rect2i(Vector2i.ZERO, image.get_size())))
		image.convert(Image.FORMAT_RGB8)
		image.resize(session.thumbnails.OUTPUT_SIZE.x, session.thumbnails.OUTPUT_SIZE.y, Image.INTERPOLATE_LANCZOS)
		result["render_saved"] = image.save_png(render + ".png") == OK \
			and image.save_webp(render + ".webp", true, session.thumbnails.WEBP_QUALITY) == OK
	return result

func _button(parent: Node, title: String) -> Button:
	for node in parent.find_children("*", "Button", true, false):
		if (node as Button).text == title:
			return node
	push_error("EDITOR: no button '%s'" % title)
	return Button.new()
