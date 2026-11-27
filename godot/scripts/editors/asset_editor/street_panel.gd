# SPDX-License-Identifier: GPL-3.0-or-later

## "Street" (`ZONE-15`): which of a corner lot's two streets the selected main entrance opens onto
## or Driveway serves, under Site → Access points. Shown for the main entrance and Driveways of an
## asset with a corner lot (Site → Footprint & frontage), or for one still naming the side street
## after the corner lot was cleared, so it can be put back on the front. A choice is the
## document's "street" command, one undo step: Rust writes the entrance's `street` key, or moves
## a Driveway onto that street's lot edge (keeping its distance from the street corner) and turns
## it into the lot, and refuses the side street without a corner lot. This panel only lists.
extends RefCounted

const STREETS := {"front": "Front street", "side": "Side street"}

var _editor: Node
var _street: OptionButton
var _row: Control
var _updating := false

func build(view: RefCounted, parent: Control) -> void:
	_editor = view._editor
	_street = view.choice_field(parent, "_anchor_street", "Street", STREETS.keys())
	for index in _street.item_count:
		_street.set_item_text(index, STREETS[_street.get_item_metadata(index)])
	_street.tooltip_text = "The street of a corner lot this access point uses. A Driveway moves onto that street's lot edge and faces into the lot; the main entrance's door is reached from that street."
	_street.item_selected.connect(_on_selected)
	_row = view.rows["_anchor_street"]
	_row.visible = false

## Show the selected anchor's street, or hide the row when it has no choice to make.
func refresh() -> void:
	if _row == null or _editor._session == null:
		return
	var index: int = _editor._selected_site_anchor_index
	var anchor: Dictionary = _editor._site_anchors_data[index] if index >= 0 and index < _editor._site_anchors_data.size() else {}
	var kind := str(anchor.get("anchor_type", ""))
	var is_door := kind == "entrance" and str(anchor.get("name", "")) == "main"
	var street := street_of(anchor)
	var hand = _editor._session.params.get("corner_side")
	var corner: bool = hand is String and not hand.is_empty()
	_row.visible = (is_door or kind == "driveway") and (corner or street == "side")
	_updating = true
	for item in _street.item_count:
		if str(_street.get_item_metadata(item)) == street:
			_street.select(item)
	_updating = false

## The street `anchor` uses as the document states it: the entrance's `street` key, or for a
## Driveway whether it faces in from the frontage edge (front) or from another edge (side, which
## validation refuses without a corner lot, so the row stays to put it back).
func street_of(anchor: Dictionary) -> String:
	if str(anchor.get("anchor_type", "")) != "driveway":
		return str(anchor.get("street", "front"))
	var outward: Vector3 = _editor._frontage_edge_outward()
	return "front" if _editor._anchor_forward(anchor).dot(-outward) > 0.5 else "side"

func _on_selected(item: int) -> void:
	if _updating:
		return
	var targets := [{"kind": "anchor", "index": _editor._selected_site_anchor_index}]
	if not _editor._menus.actions.edit("street", targets, {"street": str(_street.get_item_metadata(item))}):
		refresh()
