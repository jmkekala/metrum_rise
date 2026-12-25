# SPDX-License-Identifier: GPL-3.0-or-later

## The city's two daily warnings about its dead (`ECON-74`, `docs/economy.md#cemeteries-econ-74`):
## yesterday's burials outside the city for want of a free grave, and those of bodies no hearse
## fetched. Each is a line on the HUD's warning plate (the gridlock notice's), under the gridlock,
## stranded-walker and undo notices, and stands for the day its numbers are yesterday's. A view
## only: Rust counts, and gives a city without a cemetery nothing to show.
##
## Rust methods called: get_burial_warnings()
extends CanvasLayer

const GridlockNotice = preload("res://scripts/ui/gridlock_notice.gd")
## The numbers change once a day; this keeps up with the fastest speed.
const POLL_S := 0.5
## The HUD row of the first line: under the gridlock (0), stranded-walker (1) and undo (2) notices.
const FIRST_ROW := 3

var simulation_node: Node
var _notices: Array[Control] = []
var _shown: Dictionary = {}

func _ready() -> void:
	for i in 2:
		var notice := GridlockNotice.new()
		notice.row = FIRST_ROW + i
		add_child(notice)
		_notices.append(notice)
	var poll := Timer.new()
	poll.wait_time = POLL_S
	poll.autostart = true
	poll.timeout.connect(refresh)
	add_child(poll)

## Reads the numbers from the render snapshot, never waiting for the core, and shows them when
## they changed.
func refresh() -> void:
	if simulation_node != null:
		show_warnings(simulation_node.get_burial_warnings())

## Shows the lines for `warnings` (`no_grave`, `not_fetched`), each hidden at 0.
func show_warnings(warnings: Dictionary) -> void:
	if warnings == _shown:
		return
	_shown = warnings
	var no_grave := int(warnings.get("no_grave", 0))
	var not_fetched := int(warnings.get("not_fetched", 0))
	_notices[0].show_text("" if no_grave == 0 else
		"No free graves: %d of yesterday's dead %s buried outside the city. Build a churchyard." % [no_grave, _were(no_grave)])
	_notices[1].show_text("" if not_fetched == 0 else
		"The hearses cannot keep up: %d of the dead %s not fetched in time yesterday and %s buried outside the city." % [
			not_fetched, _were(not_fetched), _were(not_fetched)])

## The lines shown now, the empty ones left out.
func texts() -> PackedStringArray:
	var lines := PackedStringArray()
	for notice in _notices:
		if notice.text() != "":
			lines.append(notice.text())
	return lines

func _were(count: int) -> String:
	return "was" if count == 1 else "were"
