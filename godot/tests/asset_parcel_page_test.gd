# SPDX-License-Identifier: GPL-3.0-or-later

## Asset editor regression for the parcel page (`PARCEL-13` round P13h, docs/parcels.md section
## 21.6). The doors pack's grocery opens on the page in the new form: no authored site tool shows,
## its doors and its plot on the five sample parcels do, the plot is drawn on the model, and a
## loading door added and put on its wall by the page's commands changes the previewed plot, each
## one undo step. The frozen grocery, which still carries its authored site, keeps the site tools
## beside the page, takes its doors from the model's facts and drops its authored site as one
## edit that undoes. A player-placed asset keeps the tools without the page; a new house opens on
## the page. The packs are copies in the throwaway profile; the repository's stay as they are.
## Run with --asset-editor in an isolated profile.
extends SceneTree

const EditorScene = preload("res://scenes/AssetEditor.tscn")
const NEW_FORM := "kuopio-doors:building.commercial.grocery_store_1"
const OLD_FORM := "kuopio-test:building.commercial.grocery_store_1"
var failures := 0
var editor: Node
var document: Object

func _initialize() -> void:
	call_deferred("_run")

func expect(value: bool, message: String) -> void:
	if not value:
		failures += 1
		push_error(message)

# Copies the folder `from` into `to`, recursively, without the project's import records: a pack
# in user:// is read raw.
func _copy(from: String, to: String) -> void:
	DirAccess.make_dir_recursive_absolute(to)
	for file in DirAccess.get_files_at(from):
		if not file.get_extension() in ["import", "uid"]:
			expect(DirAccess.copy_absolute(from.path_join(file), to.path_join(file)) == OK, "copy " + file)
	for folder in DirAccess.get_directories_at(from):
		_copy(from.path_join(folder), to.path_join(folder))

# The grocery of `pack` with its pack file and, where the pack keeps one, its model's facts.
func _copy_grocery(pack: String) -> void:
	var from := ProjectSettings.globalize_path("res://tests/mods/" + pack)
	var to := ProjectSettings.globalize_path("user://mods/" + pack)
	var asset := "building.commercial.grocery_store_1"
	_copy(from.path_join("assets").path_join(asset), to.path_join("assets").path_join(asset))
	expect(DirAccess.copy_absolute(from.path_join("pack.toml"), to.path_join("pack.toml")) == OK, "copy the pack file")
	var facts := from.path_join("model_sources").path_join(asset + ".json")
	if FileAccess.file_exists(facts):
		DirAccess.make_dir_recursive_absolute(to.path_join("model_sources"))
		expect(DirAccess.copy_absolute(facts, to.path_join("model_sources").path_join(asset + ".json")) == OK, "copy the facts")

# Close the dialogs the session shows; returns their texts.
func _dismiss() -> Array:
	var texts := []
	for child in editor.get_children():
		if child is AcceptDialog and child.visible:
			texts.append(child.dialog_text)
			child.hide()
	return texts

func _open(id: String) -> void:
	editor._load_asset_manifest(id)
	for frame in 4:
		await process_frame

func _page() -> Dictionary:
	return editor._parcel_page.page

func _preview() -> Dictionary:
	return _page().get("preview", {})

func _doors(kind: String) -> Array:
	return _page().get("doors", []).filter(func(door): return door["kind"] == kind)

func _run() -> void:
	for pack in ["kuopio-doors", "kuopio-test"]:
		_copy_grocery(pack)
	editor = EditorScene.instantiate()
	root.add_child(editor)
	document = editor._session.document
	for frame in 4:
		await process_frame
	await _new_form()
	await _old_form()
	await _placed_and_new()
	editor.free()
	await process_frame
	if failures == 0:
		print("PASS asset_parcel_page_test")
	quit(0 if failures == 0 else 1)

# The doors pack's grocery: the page alone, its doors and plot, and door edits that move it.
func _new_form() -> void:
	await _open(NEW_FORM)
	var view = editor._view
	var page_view = editor._parcel_page.view
	expect(_page().get("form") == "generated", "the doors pack's grocery is in the new form: %s" % _page().get("form"))
	expect(not view.authored_site_tools and not view.site_picker.visible and not view.yard_preview_button.visible, "the authored site's tools are hidden")
	view.show_task("site")
	for section: Control in view.site_sections:
		expect(not section.is_visible_in_tree(), "no site section shows")
	expect(page_view.root.is_visible_in_tree() and page_view.plot_box.visible and not page_view.drop_box.visible, "the page shows its doors and plot, and nothing to drop")
	expect(_doors("main").size() == 1 and _doors("loading_door").size() == 1, "the main entrance and the loading door are listed")
	# Its two staff doors from the model's facts (round P13m): service doors, listed too.
	expect(_doors("service_door").size() == 2, "the two service doors are listed")
	expect(page_view.door_list.item_count == 4, "the doors list holds all four")
	var samples: Array = _preview().get("samples", [])
	expect(samples.size() == 5 and samples.all(func(s): return s["placed"]), "five placed samples: %s" % _preview().get("refusal"))
	expect(editor._parcel_page._plot._mesh.mesh != null, "the plot is drawn on the model")
	var before := _preview().duplicate(true)
	var state: Dictionary = document.snapshot()
	# A second loading door, placed with the editor's gesture and put on its wall: one edit each.
	expect(page_view.add_loading_door.visible and not page_view.add_entrance.visible, "a shop is offered a loading door, not a dwelling's entrance")
	editor._parcel_page.add_door("loading_door")
	editor._menus.actions.confirm()
	expect(_doors("loading_door").size() == 2, "the loading door is added")
	var added: int = int(_doors("loading_door")[1]["anchor"])
	expect(editor._selected_site_anchor_index == added, "the new door is selected")
	expect(editor._parcel_page.door_edit("to_wall"), "Put on its wall applies: %s" % [_dismiss()])
	expect(document.undo_label() == "Put door on its wall", "one undo step: %s" % document.undo_label())
	var door: Dictionary = _page()["doors"].filter(func(d): return int(d["anchor"]) == added)[0]
	expect(door["ok"], "the door stands on its wall: %s" % [door["lines"]])
	expect(_preview() != before, "the door changes the previewed plot")
	# A typed width is one edit too, and the checks follow it.
	page_view.door_width.value = 2.0
	expect(document.undo_label() == "Edit door", "the width is a door edit")
	door = _page()["doors"].filter(func(d): return int(d["anchor"]) == added)[0]
	expect(not door["ok"], "a 2 m door is too narrow for a truck: %s" % [door["lines"]])
	for step in 3:
		document.undo()
	expect(document.snapshot() == state, "the door edits undo to the document before them")
	expect(_preview() == before, "and the plot is the one before")

# The frozen grocery: tools and page side by side, doors from the facts, the authored site dropped.
func _old_form() -> void:
	await _open(OLD_FORM)
	var view = editor._view
	var page_view = editor._parcel_page.view
	expect(_page().get("form") == "authored", "the frozen grocery carries its authored site")
	expect(view.authored_site_tools and view.site_picker.visible and view.yard_preview_button.visible, "the authored site's tools stay")
	view.show_site(1)
	expect(view.site_sections[1].visible, "its access points show")
	expect(page_view.root.visible and page_view.drop_box.visible and page_view.facts_button.visible, "the page offers the facts' doors and the drop")
	var state: Dictionary = document.snapshot()
	expect(editor._parcel_page.door_edit("from_facts"), "doors from the model's facts apply: %s" % [_dismiss()])
	expect(_doors("loading_door").size() == 1 and not page_view.facts_button.visible, "the facts' goods door comes in, once")
	document.undo()
	expect(document.snapshot() == state, "and undoes")
	expect(editor._parcel_page.door_edit("drop_site"), "the authored site drops: %s" % [_dismiss()])
	expect(document.undo_label() == "Drop the authored site", "as one undo step")
	expect(_page().get("form") == "generated" and not view.authored_site_tools, "it is then in the new form")
	expect(_doors("loading_door").size() == 1, "its loading bay is kept as a loading door")
	document.undo()
	expect(document.snapshot() == state and view.authored_site_tools, "undo restores the authored site and its tools")

# A player-placed asset keeps the tools and has no page; a new house opens on the page.
func _placed_and_new() -> void:
	var view = editor._view
	document.reset({})
	editor._session.create_asset({"type": "explicit", "name": "Placed", "pack": {"pack_id": "parcel-page-test"}})
	expect(_page().get("form") == "placed" and view.authored_site_tools and view.site_picker.visible, "a player-placed asset keeps the site tools")
	expect(not editor._parcel_page.view.root.visible, "and has no parcel page")
	expect(view.task_picker.selected == view.TASKS.find("model"), "it opens in Model")
	document.reset({})
	editor._session.create_asset({"type": "residential", "name": "New house", "pack": {"pack_id": "parcel-page-test"}})
	expect(_page().get("form") == "generated" and not view.authored_site_tools, "a new house is in the new form")
	expect(view.task_picker.selected == view.TASKS.find("site"), "it opens on the parcel page")
	expect(_page().get("preview", {}).get("refusal") != null, "without a model the preview says why it has no plot")
