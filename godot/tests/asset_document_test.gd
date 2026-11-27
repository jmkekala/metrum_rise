# SPDX-License-Identifier: GPL-3.0-or-later

## Isolated authoring state regression: lossless drafts, dirty tracking and grouped history.
## No live scene, source assets or installed packs are needed.
extends SceneTree

const MeshPart = preload("res://scripts/editors/asset_editor/mesh_part.gd")

var _failures := 0

func _initialize() -> void:
	call_deferred("_run")

func _expect(value: bool, message: String) -> void:
	if not value:
		_failures += 1
		push_error(message)

func _run() -> void:
	var part := MeshPart.new()
	var authored := {"name": "Incomplete part", "lods": [{"file": "lod0.glb", "future_lod": {"keep": [1, 2]}}]}
	part.lods.append(MeshPart.Lod.new("/missing/lod0.glb", authored["lods"][0]))
	part.retain_manifest(authored)
	part.append_lod("/missing/lod1.glb")
	var edited: Dictionary = part.to_manifest()["lods"][0]
	_expect(edited["future_lod"] == authored["lods"][0]["future_lod"], "adding LODs preserves unknown metadata on existing tiers")
	_expect(not edited.has("distance_min_m") and edited["distance_max_m"] == 35.0, "LOD edits change only the authored boundary, not missing fields")
	part.remove_last_lod()
	_expect(part.to_manifest() == authored, "removing the added tier restores the original incomplete chain")
	var doc := AssetAuthoringDocument.new()
	var incomplete := {
		"params": {"display_name": "Unfinished", "mesh_parts": [], "household_capacity": null,
			"economy_profile": "missing-profile", "future_metadata": {"keep": [1, "two", null]}},
		"sources": [["/missing/lod0.glb"]],
	}
	doc.reset(incomplete)
	var returned := doc.snapshot()
	returned["params"]["future_metadata"]["keep"].clear()
	_expect(doc.snapshot() == incomplete, "snapshots must not alias document state")
	_expect(not doc.is_dirty(), "loaded document starts clean")
	var incoming := {"nested": [1, 2]}
	doc.set_parameter("external", incoming)
	incoming["nested"].clear()
	_expect(doc.snapshot()["params"]["external"]["nested"] == [1, 2], "Rust commands detach incoming mutable values")
	doc.undo()
	var callback_reads: Array = []
	var read_callback := func(): callback_reads.append(doc.snapshot())
	doc.changed.connect(read_callback)
	doc.begin_transaction("Move entrance")
	doc.set_parameter("anchors", [{"position": [1, 0, 2]}])
	doc.set_parameter("anchors", [{"position": [3, 0, 4]}])
	doc.commit_transaction()
	_expect(doc.is_dirty() and doc.undo_label() == "Move entrance", "drag is one named action")
	doc.undo()
	_expect(not doc.is_dirty() and doc.snapshot() == incomplete, "undo restores missing and unknown metadata exactly")
	doc.redo()
	_expect(doc.snapshot()["params"]["anchors"][0]["position"] == [3, 0, 4], "redo restores final drag")
	doc.mark_saved("saved.metrum-draft")
	_expect(not doc.is_dirty(), "savepoint is clean")
	doc.undo()
	_expect(doc.is_dirty(), "undo away from a savepoint is dirty")
	doc.redo()
	_expect(not doc.is_dirty(), "redo to a savepoint is clean")
	doc.begin_transaction("Cancelled conversion")
	doc.set_parameter("placement_mode", "explicit")
	doc.cancel_transaction()
	_expect(not doc.is_dirty(), "cancelled conversion changes nothing")
	doc.undo()
	doc.set_parameter("display_name", "New branch")
	_expect(not doc.can_redo(), "a new edit drops abandoned redo commands")
	for index in 110:
		doc.set_parameter("display_name", str(index))
	var undo_count := 0
	while doc.can_undo():
		doc.undo()
		undo_count += 1
	_expect(undo_count == AssetAuthoringDocument.HISTORY_LIMIT, "history memory is bounded")
	var path := "user://document-test-%d.metrum-draft" % OS.get_process_id()
	_expect(AssetAuthoringFiles.save_draft(path, incomplete).is_empty(), "incomplete draft saves without runtime validation")
	var loaded := AssetAuthoringFiles.load_draft(path)
	_expect(loaded.get("document", {}) == incomplete, "draft preserves unresolved profiles, missing meshes and hidden fields")
	var revised := incomplete.duplicate(true)
	revised["params"]["display_name"] = "Saved again"
	_expect(AssetAuthoringFiles.save_draft(path, revised).is_empty(), "draft safely replaces a previous save")
	_expect(AssetAuthoringFiles.load_draft(path).get("document", {}) == revised, "latest complete snapshot loads")
	_expect(not callback_reads.is_empty(), "changed callbacks can synchronously read Rust state without borrow conflicts")
	doc.changed.disconnect(read_callback)
	var file := FileAccess.open(path, FileAccess.WRITE)
	file.store_string('{"format":"metrum-asset-draft","version":999,"document":{}}')
	file.close()
	_expect(AssetAuthoringFiles.load_draft(path).has("error"), "unknown versions are rejected without normalization")
	DirAccess.remove_absolute(path)
	_test_corner_streets()
	_benchmark()
	if _failures == 0:
		print("PASS asset_document_test")
	quit(0 if _failures == 0 else 1)

# `ZONE-15`: the Street command moves a Driveway onto the side street's edge, 8.5 m from the street
# corner as it was on the front edge, and names the door's street; the side street needs a corner
# lot; a drag keeps a side Driveway on its edge; the lot check lays the corner's preview.
func _test_corner_streets() -> void:
	var params := {"asset_class": "building", "lot_width_cells": 4, "lot_depth_cells": 4,
		"frontage_forward": [0.0, 0.0, 1.0], "corner_side": "right", "anchors": [
		{"anchor_type": "entrance", "name": "main", "position": [15.5, 0.0, -0.75], "forward": [0.0, 0.0, 1.0]},
		{"anchor_type": "driveway", "name": "car", "position": [11.5, 0.0, 20.0], "forward": [0.0, 0.0, -1.0], "width_m": 4.0}]}
	var doc := AssetAuthoringDocument.new()
	doc.reset({"params": params})
	var driveway: Array[Dictionary] = [{"kind": "anchor", "index": 1}]
	var door: Array[Dictionary] = [{"kind": "anchor", "index": 0}]
	var side: Dictionary = doc.prepare_edit("street", driveway, {"street": "side"})
	_expect(not side.has("error"), "a corner asset's Driveway takes the side street: %s" % side.get("error", ""))
	if not side.has("error"):
		var moved: Dictionary = side["document"]["params"]["anchors"][1]
		_expect(moved["position"] == [20.0, 0.0, 11.5] and moved["forward"] == [-1.0, 0.0, 0.0], "the Driveway moves onto the side edge, into the lot: %s" % moved)
	var named: Dictionary = doc.prepare_edit("street", door, {"street": "side"})
	_expect(not named.has("error") and named["document"]["params"]["anchors"][0].get("street") == "side", "the door names the side street")
	var ordinary := params.duplicate(true)
	ordinary.erase("corner_side")
	doc.reset({"params": ordinary})
	_expect(str(doc.prepare_edit("street", door, {"street": "side"}).get("error", "")).begins_with("Only a corner lot"), "the side street needs a corner lot")
	var policy := AssetAuthoringPolicy.new()
	var dragged: Dictionary = policy.place_driveway(Vector2(20, 20), Vector2(0, 1), "right", 4.0, Vector2(15.0, 12.0), Vector2(-1, 0))
	_expect(dragged["position"] == Vector2(20, 12) and dragged["forward"] == Vector2(-1, 0), "a side Driveway slides along the side edge: %s" % dragged)
	var lot := {"anchors": params["anchors"], "site_surfaces": [], "mesh_parts": [], "frontage_forward": [0.0, 0.0, 1.0],
		"lot_half_extents": [20.0, 20.0], "corner_side": "right"}
	var payload = JSON.parse_string(policy.parking_diagnostics_json(JSON.stringify(lot), PackedFloat32Array()))
	_expect(payload is Dictionary and payload.has("corner") and not payload["corner"]["hatch"].is_empty(), "the lot check lays the corner's preview")

func _benchmark() -> void:
	if not "--benchmark-asset-document" in OS.get_cmdline_user_args():
		return
	var document := AssetAuthoringDocument.new()
	for entries in [100, 1000]:
		var metadata: Array = []
		for index in entries:
			metadata.append({"name": str(index), "values": [1, 2, 3, 4]})
		document.reset({"params": {"display_name": "", "metadata": metadata}})
		var start := Time.get_ticks_usec()
		for index in 100:
			document.set_parameter("display_name", str(index))
		var edit_us := (Time.get_ticks_usec() - start) / 100.0
		start = Time.get_ticks_usec()
		for index in 100:
			document.undo()
		var undo_us := (Time.get_ticks_usec() - start) / 100.0
		_expect(not document.is_dirty(), "benchmark undo restores the savepoint")
		print("asset_document_measure entries=%d commands=100 edit_mean_us=%.3f undo_mean_us=%.3f" % [entries, edit_us, undo_us])
