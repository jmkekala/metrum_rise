# SPDX-License-Identifier: GPL-3.0-or-later

## Two daily warnings about the city, the base of `burial_notice.gd` and `schooling_notice.gd`:
## each a line on the HUD's warning plate (the gridlock notice's), which stands for the day its
## number is yesterday's. A view only: Rust counts and decides what there is to show; a subclass
## names its rows, reads its numbers and words them.
extends CanvasLayer

const GridlockNotice = preload("res://scripts/ui/gridlock_notice.gd")
## The numbers change once a day; this keeps up with the fastest speed.
const POLL_S := 0.5

var simulation_node: Node
var _notices: Array[Control] = []
var _shown: Dictionary = {}

func _ready() -> void:
	for i in 2:
		var notice := GridlockNotice.new()
		notice.row = _first_row() + i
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
		show_warnings(_read())

## Shows the two lines for `warnings`, the empty ones hidden.
func show_warnings(warnings: Dictionary) -> void:
	if warnings == _shown:
		return
	_shown = warnings
	var lines := _lines(warnings)
	for i in _notices.size():
		_notices[i].show_text(lines[i])

## The lines shown now, the empty ones left out.
func texts() -> PackedStringArray:
	var lines := PackedStringArray()
	for notice in _notices:
		if notice.text() != "":
			lines.append(notice.text())
	return lines

# The HUD row of the first line; 0 to 2 are the gridlock, stranded-walker and undo notices.
func _first_row() -> int:
	return 3

# The numbers, from the bridge.
func _read() -> Dictionary:
	return {}

# The two lines for `_warnings`, empty for none.
func _lines(_warnings: Dictionary) -> PackedStringArray:
	return PackedStringArray(["", ""])
