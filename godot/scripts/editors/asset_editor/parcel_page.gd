# SPDX-License-Identifier: GPL-3.0-or-later

## The parcel page's controller (`PARCEL-13` round P13h, docs/parcels.md section 21.6): for a
## building that grows on parcels, what it is, its doors and its plot on five sample parcels.
## One bridge call, `AssetAuthoringDocument.parcel_page`, answers everything the page shows: who
## lays out the site, the door checks in words, the doors of the model's facts, the authored site
## to drop and the preview, all decided in Rust. It runs once a document change, never per frame.
## Edits go through the document's commands ("door", "create", "delete", parameters), each one
## undo step. With the new form (a recipe lays out the plot and the asset states no site) the
## authored site's tools are hidden; for every other asset they stay as they are.
extends RefCounted

const ParcelPageView = preload("res://scripts/editors/asset_editor/parcel_page_view.gd")
const PlotPreview = preload("res://scripts/editors/asset_editor/plot_preview.gd")
# The undo labels of the door commands.
const LABELS := {
	"mark_main": "Make main entrance", "to_wall": "Put door on its wall", "set": "Edit door",
	"from_facts": "Doors from the model's facts", "drop_site": "Drop the authored site",
}

## The last page Rust made for the document.
var page: Dictionary = {}
## The sample drawn on the model, in the report's order.
var sample := 0
var view := ParcelPageView.new()
var _editor: Node
var _plot: RefCounted
var _form := ""

func build(editor_view: RefCounted, parent: Control) -> void:
	_editor = editor_view._editor
	view.build(editor_view, parent, self)
	_plot = PlotPreview.new(_editor)

## The document changed: ask Rust for the page once, show it, and show or hide the authored
## site's tools as it says. O(the bridge call), at an edit's boundary.
func refresh(state: Dictionary) -> void:
	var session = _editor._session
	if state.get("params", {}).is_empty():
		page = {}
	else:
		page = session.document.parcel_page(session.part_bounds(), _pack())
	var form := str(page.get("form", "placed"))
	if form != _form:
		# The plot is drawn by default where the recipe alone lays out the site.
		view.show_plot.set_pressed_no_signal(form == "generated")
		_form = form
	_editor._view.set_authored_site_tools(page.get("site_tools", true))
	view.fill(page, session.params, session.descriptor, session, _selected_row())
	_show_selected_door()
	sample = clampi(sample, 0, maxi(0, page.get("preview", {}).get("samples", []).size() - 1))
	view.select_sample(sample)
	draw_plot()

## The selection changed: show the selected door, if it is one of the page's.
func selection_changed() -> void:
	if page.has("doors"):
		view.select(page, _selected_row())
		_show_selected_door()

func draw_plot() -> void:
	var samples: Array = page.get("preview", {}).get("samples", [])
	var shown := view.show_plot.button_pressed and sample < samples.size()
	_plot.draw(samples[sample] if shown else {})

func select_sample(index: int) -> void:
	sample = index
	draw_plot()

func select_door(row: int) -> void:
	var doors: Array = page.get("doors", [])
	if row >= 0 and row < doors.size():
		_editor._select_site_anchor(int(doors[row]["anchor"]))

func set_field(key: String, value: Variant) -> void:
	_editor._session.set_field(key, value)

func change_type() -> void:
	_editor._session.open_conversion()

func set_front_from_view() -> void:
	_editor._on_set_front_from_view()

## Places a new door of `kind` with the editor's placement gesture, starting at the main
## entrance: the create command makes it (Rust refuses a dwelling's entrance the building may
## not have); a click confirms it, Escape cancels.
func add_door(kind: String) -> void:
	var main: int = _editor._main_entrance_index()
	var start: Vector3 = _editor._anchor_position(_editor._site_anchors_data[main]) if main >= 0 else Vector3.ZERO
	_editor._menus.actions.begin_placement("create", [], {"kind": kind}, Vector3(start.x, 0, start.z))

func delete_door() -> void:
	var anchor := _selected_anchor()
	if anchor >= 0:
		_editor._menus.actions.edit("delete", [{"kind": "anchor", "index": anchor}])

## A door command of the page (`parcel_page::edit` in Rust): "mark_main", "to_wall" and "set"
## on the selected door; "from_facts" and "drop_site" on the asset. One undo step; Rust's refusal
## is shown in words. Returns whether it applied.
func door_edit(op: String, args: Dictionary = {}) -> bool:
	var session = _editor._session
	var targets: Array[Dictionary] = []
	var anchor := _selected_anchor()
	if op in ["mark_main", "to_wall", "set"] and anchor >= 0:
		targets.append({"kind": "anchor", "index": anchor})
	var command := args.duplicate()
	command.merge({"op": op, "part_bounds": session.part_bounds(), "pack": _pack()}, true)
	session.document.commit_transaction()
	var result: Dictionary = session.document.prepare_edit("door", targets, command)
	if result.has("error"):
		session.message(str(result.error))
		return false
	session.document.apply(result.document, LABELS.get(op, "Edit door"))
	_editor._menus.actions.select(result.selection)
	return true

func set_door(value: float, field: String) -> void:
	if _editor._session.rendering:
		return
	door_edit("set", {"field": field, "value": value})

# The page row of the selected anchor, or -1.
func _selected_row() -> int:
	var anchor: int = _editor._selected_site_anchor_index
	var doors: Array = page.get("doors", [])
	for row in doors.size():
		if int(doors[row]["anchor"]) == anchor:
			return row
	return -1

func _selected_anchor() -> int:
	var row := _selected_row()
	return int(page["doors"][row]["anchor"]) if row >= 0 else -1

func _show_selected_door() -> void:
	var anchor := _selected_anchor()
	if anchor < 0 or anchor >= _editor._site_anchors_data.size():
		return
	var data: Dictionary = _editor._site_anchors_data[anchor]
	view.show_door(_editor._anchor_position(data), _editor._yaw_from_forward(_editor._anchor_forward(data)), _editor._anchor_number(data, "width_m", 0.0))

# The folder of the asset's pack in the profile's mods, which keeps its model draft ledger.
func _pack() -> String:
	var pack_id := str(_editor._session.params.get("pack_id", ""))
	return "" if pack_id.is_empty() else ProjectSettings.globalize_path("user://mods/" + pack_id)
