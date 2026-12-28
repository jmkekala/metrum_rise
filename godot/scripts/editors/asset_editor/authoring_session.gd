# SPDX-License-Identifier: GPL-3.0-or-later

## Asset-authoring workflow: documents, commands, dialogs, validation and publication.
## Rust owns applicability and gameplay contracts. The view and preview are document projections.
extends RefCounted

const Adapter = preload("res://scripts/editors/asset_editor/document_adapter.gd")
const CreationDialog = preload("res://scripts/editors/asset_editor/creation_dialog.gd")
const MeshImportDialog = preload("res://scripts/editors/mesh_import_dialog.gd")
const PreviewGeometry = preload("res://scripts/editors/asset_editor/preview_geometry.gd")
const ColourSchemes = preload("res://scripts/editors/asset_editor/colour_schemes.gd")
const ThumbnailCapture = preload("res://scripts/editors/asset_editor/thumbnail_capture.gd")

# The sizes packs named a yard hedge by before there was one hedge; each means that hedge.
const OLD_HEDGES := ["low", "medium", "tall"]

var document := AssetAuthoringDocument.new()
var policy := AssetAuthoringPolicy.new()
var params: Dictionary = {}
var descriptor: Dictionary = {}
var rendering := false
var ready := false
var has_document := false
var colours: RefCounted
var thumbnails: RefCounted
var _editor: Node
var _adapter: RefCounted
var _capturing := false
var _creation: ConfirmationDialog
var _guard: ConfirmationDialog
var _after_save: Callable
var _catalog_error := ""
var _issues: Array = []
# The lot check's non-blocking warnings and notes on Driveways by a side edge (`TOOLS-50`): listed
# under Validate & export after the issues, never blocking export.
var _warnings: Array = []

func _init(editor: Node) -> void:
	_editor = editor
	_adapter = Adapter.new(editor)
	colours = ColourSchemes.new(editor)
	thumbnails = ThumbnailCapture.new(editor)

func initialize() -> void:
	_catalog_error = policy.reload_catalog()
	var view = _editor._view
	for key: String in view.fields:
		var control: Control = view.fields[key]
		if not key.begins_with("_"):
			if control is LineEdit:
				control.text_changed.connect(func(value): set_field(key, value))
			elif control is SpinBox:
				control.value_changed.connect(func(value): set_field(key, value))
			elif control is OptionButton:
				control.item_selected.connect(func(index): set_field(key, control.get_item_metadata(index)))
			elif key == "yard_hedge_edges":
				for check: CheckBox in control.get_children():
					check.toggled.connect(func(_on): set_field(key, _checked_edges(control)))
		var focus_control: Control = control.get_line_edit() if control is SpinBox else control
		if focus_control is LineEdit:
			focus_control.focus_entered.connect(func(): document.begin_transaction("Edit " + key.trim_prefix("_")))
			focus_control.focus_exited.connect(document.commit_transaction)
	document.changed.connect(_document_changed)
	ready = true
	_editor.get_tree().auto_accept_quit = false
	document.reset({})

func refresh_catalog() -> void:
	_catalog_error = policy.reload_catalog()
	if ready:
		_document_changed()

func set_field(key: String, value: Variant) -> void:
	if rendering or not ready or not has_document:
		return
	if key == "tags":
		var tags: Array = []
		for tag in str(value).split(",", false):
			if not tag.strip_edges().is_empty():
				tags.append(tag.strip_edges())
		value = tags
	elif key in ["asset_set", "economy_profile", "interior"] and str(value).is_empty():
		value = null
	document.set_parameter(key, value, "Edit " + key)

func _document_changed() -> void:
	_editor._yard_preview.exit()
	if not ready:
		return
	rendering = true
	_editor._view.export_result.visible = false
	_editor._view.validate_result.visible = false
	var state := document.snapshot()
	params = state.get("params", {})
	has_document = not state.is_empty()
	_editor._view.set_document_open(has_document)
	if not has_document:
		colours.refresh(state)
		descriptor = {}
		_issues.clear()
		_warnings.clear()
		_editor.get_window().title = "Asset editor — Metrum Rise"
		rendering = false
		return
	descriptor = JSON.parse_string(policy.inspect_json(JSON.stringify(params)))["descriptor"]
	var view = _editor._view
	view._preview_panel.set_asset_window_profile(str(params.get("zone_type", "")) == "residential")
	_editor._preview.set_window_interior(str(params["interior"]) if params.get("interior") != null else "")
	view._preview_panel.set_asset_window_brightness(PreviewGeometry.number(params, "window_brightness", 3.0))
	for key: String in view.fields:
		if key.begins_with("_"):
			continue
		var control: Control = view.fields[key]
		var value = params.get(key)
		control.set_block_signals(true)
		if control is LineEdit:
			var display := ", ".join(value.map(func(tag): return str(tag))) if key == "tags" and value is Array else str(value if value != null else "")
			if control.text != display:
				control.text = display
		elif control is SpinBox:
			control.value = PreviewGeometry.number(params, key, 3.0 if key == "window_brightness" else 0.0)
		elif control is OptionButton:
			_update_choices(key, control, value)
		elif control is Label and key == "service_class":
			control.text = str(value if value != null else "")
		elif key == "yard_hedge_edges":
			# An asset without the list lines all four edges, as the manifest does.
			for check: CheckBox in control.get_children():
				check.button_pressed = not (value is Array) or (value as Array).has(str(check.name))
		control.set_block_signals(false)
		if key not in ["asset_id", "display_name", "tags"]:
			view.rows[key].visible = descriptor.get("fields", []).has(key)
	for key in ["gameplay"]:
		var group: Dictionary = view.advanced_groups[key]
		var applicable := false
		for child in group["body"].get_children():
			applicable = applicable or child.visible
		group["toggle"].visible = applicable
		group["body"].visible = applicable and group["toggle"].button_pressed
	view.type_label.text = "%s\n%s" % [str(descriptor.get("kind", "unsupported")).capitalize(), str(descriptor.get("placement", ""))]
	if str(params.get("asset_id", "")).is_empty():
		view.type_label.text = "Create or open an asset to begin."
	_editor._update_pack_summary()
	# Read-only: the workers the game uses and where they come from, worded in Rust (`TOOLS-38`).
	view.derived_workers.text = str(descriptor.get("workers", ""))
	view.derived_workers.visible = not view.derived_workers.text.is_empty()
	view.rows["flat_size_m2"].get_child(0).text = "Farmhouse area (m²)" if descriptor.get("kind") == "farm" else "Apartment area (m²)"
	view._economy_profile_status_lbl.text = _catalog_error if not _catalog_error.is_empty() and descriptor.get("fields", []).has("economy_profile") else str(descriptor.get("service_note", ""))
	view._economy_profile_status_lbl.visible = not view._economy_profile_status_lbl.text.is_empty()
	view.catalog_refresh.visible = descriptor.get("fields", []).has("economy_profile")
	var thumbnail_source := str(state.get("thumbnail_source", ""))
	if thumbnail_source != thumbnails.path():
		thumbnails.load_image(thumbnail_source)
	if not _capturing:
		_adapter.render(state)
	# After rendering, so the parts' bounds are the loaded meshes'.
	_editor._parcel_page.refresh(state)
	_preview_yard_hedge()
	_preview_grave_rows()
	colours.refresh(state)
	selection_changed()
	view.undo_button.disabled = not document.can_undo()
	view.redo_button.disabled = not document.can_redo()
	view.undo_button.tooltip_text = document.undo_label()
	view.redo_button.tooltip_text = document.redo_label()
	_editor.get_window().title = "%s%s — Asset editor" % ["* " if document.is_dirty() else "", str(params.get("display_name", ""))]
	rendering = false
	validate()

func _update_choices(key: String, control: OptionButton, value: Variant) -> void:
	control.clear()
	var selected := str(value if value != null else "")
	var choices: Array = []
	if key == "density":
		for density in _editor._density_types_by_zone.get(str(params.get("zone_type", "")), []):
			choices.append({"id": density, "label": str(density).capitalize()})
	elif key == "yard_hedge":
		choices.append_array([{"id": "none", "label": "None"}, {"id": "clipped", "label": "Hedge"}])
		if selected.is_empty():
			selected = "none"
		elif selected in OLD_HEDGES:
			selected = "clipped"
	elif key == "interior":
		choices.append_array([{"id": "", "label": "Automatic"}, {"id": "home", "label": "Home"}, {"id": "shop", "label": "Shop"},
			{"id": "office", "label": "Office"}, {"id": "hall", "label": "Hall"}, {"id": "none", "label": "Nothing, plain glass"}])
	elif key == "economy_profile":
		choices.append({"id": "", "label": "Unassigned"})
		for profile: Dictionary in descriptor.get("profiles", []):
			choices.append({"id": profile["id"], "label": profile["id"]})
	var found := false
	for choice: Dictionary in choices:
		control.add_item(str(choice["label"]))
		var index := control.item_count - 1
		control.set_item_metadata(index, choice["id"])
		if str(choice["id"]) == selected:
			control.select(index)
			found = true
	if not found and not selected.is_empty():
		control.add_item("Preserved — " + selected)
		control.set_item_metadata(control.item_count - 1, selected)
		control.set_item_disabled(control.item_count - 1, true)
		control.select(control.item_count - 1)

func _checked_edges(edges: Control) -> Array:
	var checked: Array = []
	for check: CheckBox in edges.get_children():
		if check.button_pressed:
			checked.append(str(check.name))
	return checked

func capture_geometry(label: String = "Edit geometry") -> void:
	if not ready or not has_document or rendering or _editor._updating_site_anchor_controls or _editor._updating_site_surface_controls or _editor._suppress_part_transform_changed:
		return
	_capturing = true
	document.apply(_adapter.capture(document.snapshot()), label)
	_capturing = false

func relink_selected_part(lod_index: int = 0) -> void:
	var index: int = _editor._selected_part_index
	if index < 0:
		return
	var part = _editor._parts[index]
	var revision: int = _editor._menus.generation
	var dialog := MeshImportDialog.new()
	dialog.theme_mode = _editor._view._theme_mode
	dialog.mesh_selected.connect(func(path):
		var current_index: int = _editor._parts.find(part)
		if revision != _editor._menus.generation or current_index < 0:
			return
		_editor._last_glb_dir = path.get_base_dir()
		_editor._save_config()
		replace_part_source(current_index, path, lod_index)
		_editor._select_mesh_part(current_index)
		_editor._on_preview_lod_selected(lod_index)
	)
	_editor.add_child(dialog)
	dialog.title = "Replace LOD%d" % lod_index
	dialog.open(_editor._last_glb_dir)

func replace_part_source(index: int, path: String, lod_index: int = 0) -> void:
	var next := document.snapshot()
	var entry: Dictionary = next["params"]["mesh_parts"][index]
	if entry.get("lods", []).is_empty():
		entry["lods"] = [{"file": path.get_file(), "distance_min_m": 0.0}]
	else:
		entry["lods"][lod_index]["file"] = path.get_file()
	if not next.has("sources"):
		next["sources"] = []
	while next["sources"].size() <= index:
		next["sources"].append([])
	while next["sources"][index].size() <= lod_index:
		next["sources"][index].append("")
	next["sources"][index][lod_index] = path
	_adapter.forget_sources()
	document.apply(next, "Replace LOD%d source" % lod_index)

func selection_changed() -> void:
	var view = _editor._view
	view.update_context_actions()
	if view.part_properties == null:
		return
	_editor._parcel_page.selection_changed()
	view.part_properties.visible = _editor._has_selected_mesh_part()
	view.anchor_properties.visible = _editor._selected_site_anchor_index >= 0
	view.surface_properties.visible = _editor._selected_site_surface_index >= 0
	if view.part_properties.visible or view.anchor_properties.visible or view.surface_properties.visible:
		_editor._preview.set_scale_reference_selected(false)
	var anchor: Dictionary = _editor._site_anchors_data[_editor._selected_site_anchor_index] if view.anchor_properties.visible else {}
	var kind := str(anchor.get("anchor_type", ""))
	for key in ["_anchor_vehicle", "_anchor_width"]:
		view.rows[key].visible = kind in ["driveway", "parking", "loading_bay"]
	view.rows["_anchor_length"].visible = kind in ["parking", "loading_bay"]
	if not rendering and not _editor._selection.applying_selection and not _editor._selection.pressed:
		if view.anchor_properties.visible:
			view.show_task("site")
			view.show_site(1)
		elif view.surface_properties.visible:
			view.show_task("site")
			view.show_site(2)
		elif view.part_properties.visible:
			view.show_task("model")

func new_asset_dialog(pack_id: String = "", type_id: String = "") -> void:
	guard(func():
		_creation = CreationDialog.new()
		_creation.theme_mode = _editor._view._theme_mode
		_editor.add_child(_creation)
		_release_on_hide(_creation)
		_creation.configure(JSON.parse_string(policy.types_json()), _editor._known_packs, pack_id if not pack_id.is_empty() else str(params.get("pack_id", "")))
		_creation.select_type(type_id)
		_creation.create_requested.connect(create_asset)
		_creation.create_pack_requested.connect(_editor._open_new_pack_dialog)
		_editor._view._apply_editor_theme(_creation)
		_creation.popup_centered()
	)

func create_asset(selection: Dictionary) -> void:
	var result: Dictionary = JSON.parse_string(policy.conversion_json("{}", str(selection["type"]), str(selection.get("subtype", ""))))
	if result.has("error"):
		message(str(result["error"]))
		return
	var data: Dictionary = result["document"]
	var pack: Dictionary = selection["pack"]
	data.merge({"display_name": selection["name"], "asset_id": "building.%s.%s" % [selection["type"], _editor._asset_id_slug_from_display_name(selection["name"])],
		"pack_id": pack["pack_id"], "pack_name": pack.get("display_name", pack["pack_id"]), "pack_author": pack.get("author", ""),
		"lot_width_cells": 2, "lot_depth_cells": 2, "mesh_parts": [], "anchors": [], "site_surfaces": [], "tags": []}, true)
	document.reset({"params": data, "sources": [], "origin": {}}, false)
	# A building a parcel recipe lays out opens on its parcel page, at the top of Site.
	_editor._view.show_task("site" if _editor._parcel_page.page.get("form") == "generated" else "model")
	if not str(selection.get("model", "")).is_empty():
		_editor._on_glb_file_selected(selection["model"])

func load_manifest(data: Dictionary) -> void:
	var pack_id := str(data.get("pack_id", ""))
	var directory := ProjectSettings.globalize_path("user://mods/%s/assets/%s" % [pack_id, data.get("asset_id", "")])
	var pack = JSON.parse_string(_editor.sim.get_pack_manifest_json(directory.get_base_dir().get_base_dir()))
	var metadata := data.duplicate(true)
	metadata["pack_name"] = pack.get("display_name", pack_id) if pack != null else pack_id
	metadata["pack_author"] = pack.get("author", "") if pack != null else ""
	var sources: Array = []
	for part: Dictionary in metadata.get("mesh_parts", []):
		var paths: Array = []
		for lod: Dictionary in part.get("lods", []):
			paths.append(directory.path_join(str(lod.get("file", ""))))
		sources.append(paths)
	var thumbnail_source := directory.path_join(str(metadata["thumbnail"])) if metadata.get("thumbnail") != null else ""
	_adapter.forget_sources()
	var colour_sources: Dictionary = JSON.parse_string(AssetAuthoringPolicy.colour_sources_json(JSON.stringify(metadata), directory))
	document.reset({"params": metadata, "sources": sources, "colour_sources": colour_sources.get("sources", {}), "origin": {"pack_id": pack_id, "asset_id": data.get("asset_id", "")}, "thumbnail_source": thumbnail_source})
	thumbnails.load_image(thumbnail_source)
	_editor._view.show_task("model")

func choose_pack(pack: Dictionary) -> void:
	if rendering or not ready:
		return
	if is_instance_valid(_creation) and _creation.visible:
		_creation.set_packs(_editor._known_packs, str(pack["pack_id"]))
		return
	var next := document.snapshot()
	next["params"].merge({"pack_id": pack["pack_id"], "pack_name": pack.get("display_name", pack["pack_id"]), "pack_author": pack.get("author", "")}, true)
	document.apply(next, "Change destination pack")

func undo() -> void:
	document.commit_transaction()
	document.undo()

func redo() -> void:
	document.commit_transaction()
	document.redo()

func open_conversion() -> void:
	var dialog := ConfirmationDialog.new()
	dialog.title = "Change asset type"
	dialog.get_ok_button().text = "Review changes…"
	var body := VBoxContainer.new()
	dialog.add_child(body)
	var type := OptionButton.new()
	var subtype := OptionButton.new()
	body.add_child(type)
	body.add_child(subtype)
	var catalog: Dictionary = JSON.parse_string(policy.types_json())
	for item: Dictionary in catalog["types"]:
		type.add_item(item["label"])
		type.set_item_metadata(type.item_count - 1, item["id"])
	for item: Dictionary in catalog["services"]:
		subtype.add_item(item["label"])
		subtype.set_item_metadata(subtype.item_count - 1, item["id"])
	subtype.visible = false
	type.item_selected.connect(func(index): subtype.visible = type.get_item_metadata(index) == "service")
	dialog.confirmed.connect(func():
		dialog.hide()
		_review_conversion(str(type.get_item_metadata(type.selected)), str(subtype.get_item_metadata(subtype.selected)))
	)
	_editor.add_child(dialog)
	_release_on_hide(dialog)
	_editor._view._apply_editor_theme(dialog)
	dialog.popup_centered(Vector2i(520, 180))

func _review_conversion(target: String, subtype: String) -> void:
	var result: Dictionary = JSON.parse_string(policy.conversion_json(JSON.stringify(params), target, subtype))
	if result.has("error"):
		message(result["error"])
		return
	var lines: Array[String] = ["Only the following authored fields will change:"]
	for change: Dictionary in result["changes"]:
		lines.append("%s: %s → %s" % [change["field"], JSON.stringify(change["before"]), JSON.stringify(change["after"])])
	if result["changes"].is_empty():
		message("This asset already has the selected type.")
		return
	var confirm := ConfirmationDialog.new()
	confirm.title = "Confirm type conversion"
	confirm.dialog_text = "\n".join(lines)
	confirm.get_ok_button().text = "Apply conversion"
	confirm.confirmed.connect(func():
		var next := document.snapshot()
		next["params"] = result["document"]
		document.apply(next, "Convert asset type")
	)
	_editor.add_child(confirm)
	_release_on_hide(confirm)
	_editor._view._apply_editor_theme(confirm)
	confirm.popup_centered()

func guard(action: Callable) -> void:
	if _editor._menus.actions != null:
		_editor._menus.actions.cancel()
	document.commit_transaction()
	if is_instance_valid(_guard) and _guard.visible:
		return
	_after_save = Callable()
	if not document.is_dirty():
		action.call()
		return
	_guard = ConfirmationDialog.new()
	_guard.title = "Unsaved asset draft"
	_guard.dialog_text = "Save your changes as a draft before continuing?"
	_guard.get_ok_button().text = "Discard changes"
	_guard.add_button("Save draft", false, "save")
	_guard.confirmed.connect(func():
		_guard.hide()
		action.call()
	)
	_guard.confirmed.connect(func(): _after_save = Callable())
	_guard.canceled.connect(func(): _after_save = Callable())
	_guard.custom_action.connect(func(_id):
		_after_save = action
		_guard.hide()
		save_draft()
	)
	_editor.add_child(_guard)
	_release_on_hide(_guard)
	_editor._view._apply_editor_theme(_guard)
	_guard.popup_centered(Vector2i(540, 200))

func save_draft() -> void:
	if not has_document:
		return
	document.commit_transaction()
	if document.draft_path().is_empty():
		save_draft_as()
	else:
		_save_to(document.draft_path())

func save_draft_as() -> void:
	if not has_document:
		return
	_file_dialog(FileDialog.FILE_MODE_SAVE_FILE, _save_to)

func open_draft_dialog() -> void:
	guard(func(): _file_dialog(FileDialog.FILE_MODE_OPEN_FILE, load_draft))

func _file_dialog(mode: int, selected: Callable) -> void:
	var dialog := FileDialog.new()
	dialog.access = FileDialog.ACCESS_FILESYSTEM
	dialog.file_mode = mode
	dialog.filters = PackedStringArray(["*.metrum-draft ; Metrum asset draft"])
	dialog.current_file = str(params.get("asset_id", "asset")) + ".metrum-draft" if mode == FileDialog.FILE_MODE_SAVE_FILE else ""
	dialog.file_selected.connect(func(path):
		dialog.hide()
		selected.call(path)
	)
	dialog.canceled.connect(func(): _after_save = Callable())
	_editor.add_child(dialog)
	_release_on_hide(dialog)
	_editor._view._apply_editor_theme(dialog)
	dialog.popup_centered(Vector2i(760, 520))

func _save_to(path: String) -> void:
	var error := AssetAuthoringFiles.save_draft(path, document.snapshot())
	if not error.is_empty():
		_after_save = Callable()
		message(error)
		return
	document.mark_saved(path)
	if _after_save.is_valid():
		var action := _after_save
		_after_save = Callable()
		if is_instance_valid(_guard):
			_guard.hide()
		action.call()

func load_draft(path: String) -> void:
	var result := AssetAuthoringFiles.load_draft(path)
	if result.has("error"):
		message(result["error"])
		return
	_adapter.forget_sources()
	document.reset(result["document"], true, path)
	thumbnails.load_image(str(result["document"].get("thumbnail_source", "")))
	_editor._view.show_task("model")

## Grows (or, with a negative count, shrinks) the lot by `cells` 10 m cells at the back only:
## the lot is centred on the asset's origin, so the dimension running away from the street
## changes and everything placed on the lot moves half the change towards the street, which
## keeps the street side, driveway and house where they were and opens a back yard behind.
func extend_lot_at_back(cells: int) -> void:
	if not ready or not has_document:
		return
	document.commit_transaction()
	capture_geometry("Finish geometry edit")
	var state := document.snapshot()
	var p: Dictionary = state["params"]
	var front := Vector2(0.0, 1.0)
	if p.get("frontage_forward") is Array:
		front = Vector2(float(p["frontage_forward"][0]), float(p["frontage_forward"][2]))
	# The lot axis the frontage is snapped to, as the yard hedge plan snaps it.
	var across_x := absf(front.x) > absf(front.y)
	var key := "lot_width_cells" if across_x else "lot_depth_cells"
	var size := int(PreviewGeometry.number(p, key, 2)) + cells
	if size < 1:
		return
	var toward_street := Vector2(signf(front.x), 0.0) if across_x else Vector2(0.0, -1.0 if front.y < 0.0 else 1.0)
	var shift := toward_street * float(cells) * 5.0
	p[key] = size
	for item: Dictionary in p.get("mesh_parts", []) + p.get("anchors", []):
		item["position"][0] = float(item["position"][0]) + shift.x
		item["position"][2] = float(item["position"][2]) + shift.y
	for surface: Dictionary in p.get("site_surfaces", []):
		for vertex: Array in surface.get("vertices", []):
			vertex[0] = float(vertex[0]) + shift.x
			vertex[1] = float(vertex[1]) + shift.y
	var beds: Array = p.get("grave_beds", []).duplicate()
	for rect in ["pile_bed", "pull_over"]:
		if p.get(rect) is Dictionary:
			beds.append(p[rect])
	for bed: Dictionary in beds:
		for corner: Array in [bed["min"], bed["max"]]:
			corner[0] = float(corner[0]) + shift.x
			corner[1] = float(corner[1]) + shift.y
	document.apply(state, "Extend lot at back" if cells > 0 else "Trim lot at back")

## The document with the loaded mesh parts as they stand, for the yard's plans: Rust reads their
## footprints and, with `part_bounds()`, their walls as a placed building's (`BUILD-06` F3).
func yard_document() -> String:
	var data: Dictionary = params.duplicate()
	data["mesh_parts"] = _adapter.geometry()["mesh_parts"]
	return JSON.stringify(data)

## Each mesh part's imported LOD0 bounds in mesh-root coordinates, six floats per part in part
## order (minimum, then maximum): the parking check cuts each vehicle class's walls from them,
## less the passages, as the game does from the bounds it imports.
func part_bounds() -> PackedFloat32Array:
	var bounds := PackedFloat32Array()
	for part in _editor._parts:
		var box: AABB = part.aabb
		bounds.append_array([box.position.x, box.position.y, box.position.z, box.end.x, box.end.y, box.end.z])
	return bounds

func _preview_yard_hedge() -> void:
	# After rendering, so the rows keep off the walls of the meshes now shown, as the game's do.
	var rows = JSON.parse_string(policy.yard_hedge_rows_json(yard_document(), part_bounds()))
	var hedge := str(params.get("yard_hedge", ""))
	_editor._preview.set_yard_hedge(rows if rows is Array and (hedge == "clipped" or hedge in OLD_HEDGES) else [])

## Every grave row of the beds, as the game lays them (`PARCEL-98`), or every stack of a log landing's
## pile bed (`ECON-82`): planned in Rust, the row props read from the pack the asset belongs to.
func _preview_grave_rows() -> void:
	var beds = params.get("grave_beds")
	if (not (beds is Array) or beds.is_empty()) and not (params.get("pile_bed") is Dictionary):
		_editor._preview.set_grave_rows([])
		return
	var assets := ProjectSettings.globalize_path("user://mods/%s/assets" % params.get("pack_id", ""))
	_editor._preview.set_grave_rows(policy.grave_rows(JSON.stringify(params), assets))

## Revalidate button: validates and says what it found, since an unchanged issue list otherwise
## looks as if nothing happened.
func revalidate() -> void:
	if not ready or not has_document:
		return
	validate()
	var time := Time.get_time_string_from_system()
	if _issues.is_empty():
		var warned := "" if _warnings.is_empty() else ", %d warning(s) listed below" % _warnings.size()
		_show_result(_editor._view.validate_result, "Checked at %s: no issues%s, ready to export." % [time, warned], true)
	else:
		_show_result(_editor._view.validate_result, "Checked at %s: %d issue(s), listed below." % [time, _issues.size()], false)

func validate() -> void:
	if not ready or not has_document:
		return
	# Rust lists what blocks export and the warnings, in order (`TOOLS-52`): the inspection,
	# colour textures, LOD files, the parts' lot fit, rejected access points (a rejected spot never
	# takes a car; a loading bay blocks only with a freight gate, `PARK-19`) and passages. The
	# asset command-line tool's check lists the same.
	var result: Dictionary = JSON.parse_string(policy.export_issues_json(JSON.stringify(document.snapshot()),
		JSON.stringify(_editor._lot_check_params()), part_bounds()))
	_issues = result.get("issues", [])
	_warnings = result.get("warnings", [])
	var view = _editor._view
	var tiers := 0
	for part in _editor._parts:
		tiers += part.lods.size()
	view.export_summary.text = "Destination: user://mods/%s/assets/%s\n%d mesh part(s), %d authored LOD meshes.\nThumbnail: %s" % [str(params.get("pack_id", "")), str(params.get("asset_id", "")), _editor._parts.size(), tiers, str(params.get("thumbnail", "Not captured"))]
	for child in view.issues_box.get_children():
		view.issues_box.remove_child(child)
		child.queue_free()
	for issue: Dictionary in _issues:
		var button: Button = view.button(view.issues_box, str(issue["message"]), func(): resolve_issue(issue))
		button.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	for warning: Dictionary in _warnings:
		var button: Button = view.button(view.issues_box, str(warning["message"]), func(): resolve_issue(warning))
		button.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
		button.add_theme_color_override("font_color", _editor.NOTE_COLOR)
	view.status.text = "%s\n%s" % ["Unsaved changes" if document.is_dirty() else "No unsaved changes", "Ready to export" if _issues.is_empty() else "%d issue(s) — open Validate & export" % _issues.size()]
	view._apply_editor_theme(view.issues_box)

func resolve_issue(issue: Dictionary) -> void:
	var field := str(issue["field"])
	var view = _editor._view
	if issue.has("anchor"):
		_editor._menus.actions.properties({"kind": "anchor", "index": int(issue["anchor"])})
	elif field == "pack_id":
		view.show_task("overview")
		_editor._open_pack_select_menu(view._pack_set_btn)
	elif field == "type":
		open_conversion()
	elif issue.has("replacement") or (field == "economy_profile" and not descriptor.get("fields", []).has(field)):
		# Legacy metadata stays intact until the author explicitly resolves it.
		var confirm := ConfirmationDialog.new()
		confirm.title = "Resolve preserved metadata"
		var replacement = issue.get("replacement")
		confirm.dialog_text = "%s: %s → %s\n\nApply this correction? All other metadata will be preserved. You can undo this change." % [field, JSON.stringify(params.get(field)), JSON.stringify(replacement)]
		confirm.get_ok_button().text = "Apply correction"
		confirm.confirmed.connect(func(): document.set_parameter(field, replacement, "Resolve " + field))
		_editor.add_child(confirm)
		_release_on_hide(confirm)
		view._apply_editor_theme(confirm)
		confirm.popup_centered(Vector2i(560, 220))
	else:
		view.reveal_field(str(issue["section"]), field)

func publish(move_original: bool = false) -> void:
	if not has_document:
		return
	document.commit_transaction()
	capture_geometry("Finish geometry edit")
	validate()
	if not _issues.is_empty():
		_editor._view.show_task("validate")
		_show_result(_editor._view.export_result, "Not exported: resolve the issues above first.", false)
		return
	var state := document.snapshot()
	var output := ProjectSettings.globalize_path("user://mods/" + str(params["pack_id"]))
	var error := AssetAuthoringFiles.publish_document(JSON.stringify(state), output)
	if not error.is_empty():
		_show_result(_editor._view.export_result, "Export failed: " + error, false)
		message("Export failed: " + error)
		return
	var note := AssetAuthoringFiles.door_steps_note(JSON.stringify(state))
	var origin: Dictionary = state.get("origin", {})
	var asset_directory := output.path_join("assets").path_join(str(params["asset_id"]))
	state["colour_sources"] = JSON.parse_string(AssetAuthoringPolicy.colour_sources_json(JSON.stringify(params), asset_directory)).get("sources", {})
	for index in _editor._parts.size():
		for tier in _editor._parts[index].lods.size():
			state["sources"][index][tier] = asset_directory.path_join(_editor._parts[index].lods[tier].file)
	if params.get("thumbnail") != null:
		state["thumbnail_source"] = asset_directory.path_join(str(params["thumbnail"]))
	state["origin"] = {"pack_id": params["pack_id"], "asset_id": params["asset_id"]}
	document.apply(state, "Publish runtime asset")
	# Publication persists this revision too, while leaving any draft file/path untouched.
	document.mark_saved(document.draft_path())
	if move_original:
		_editor._move_original_asset_after_export(str(origin.get("pack_id", "")), str(origin.get("asset_id", "")), str(params["pack_id"]), str(params["asset_id"]))
	_editor._refresh_asset_browser()
	_editor._view.status.text = "Runtime asset exported. No unsaved changes."
	_editor._log("Runtime asset exported: " + str(params["asset_id"]))
	_show_result(_editor._view.export_result, ("Exported to %s:%s at %s. %s" % [
		params["pack_id"], params["asset_id"], Time.get_time_string_from_system(), note]).strip_edges(), true)

# A button's outcome line. Publishing re-renders the document before export reports, so the
# line survives until the next edit clears it.
func _show_result(label: Label, text: String, ok: bool) -> void:
	label.text = text
	label.add_theme_color_override("font_color", Color(0.45, 0.85, 0.5) if ok else Color(0.95, 0.45, 0.4))
	label.visible = true

## Show the capture frame so the shot can be composed before it is taken.
func begin_thumbnail_framing() -> void:
	thumbnails.begin()

## Capture immediately at the fixed output size, skipping the framing step.
func capture_thumbnail() -> void:
	await thumbnails.capture()

func message(text: String) -> void:
	var dialog := AcceptDialog.new()
	dialog.dialog_text = text
	# Error dialogs must belong to the active modal, never compete with it.
	var parent: Node = _guard if is_instance_valid(_guard) and _guard.visible else _editor
	parent.add_child(dialog)
	_release_on_hide(dialog)
	_editor._view._apply_editor_theme(dialog)
	dialog.popup_centered(Vector2i(540, 180))

func _release_on_hide(window: Window) -> void:
	window.visibility_changed.connect(func():
		if not window.visible:
			window.queue_free()
	)
