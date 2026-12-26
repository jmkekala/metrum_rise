# SPDX-License-Identifier: GPL-3.0-or-later

## Two daily warnings about the city, the base of `burial_notice.gd` and `schooling_notice.gd`:
## each a line on the HUD's warning plate (the gridlock notice's), shown for a few seconds in the
## topmost free row when a new day changes its number, and not while the player drives. A view only:
## Rust counts and decides what there is to show; a subclass reads its numbers and words them.
extends CanvasLayer

const GridlockNotice = preload("res://scripts/ui/gridlock_notice.gd")
## The numbers change once a day; this keeps up with the fastest speed.
const POLL_S := 0.5
## How long a warning stands, in seconds the player can see it.
const HOLD_S := 8.0

var simulation_node: Node
## Whether the player drives, when the warnings wait.
var is_driving := func() -> bool: return false
var _notices: Array[Control] = []
var _shown: Dictionary = {}
var _left_s := 0.0

func _ready() -> void:
	for i in 2:
		var notice := GridlockNotice.new()
		add_child(notice)
		_notices.append(notice)
	var poll := Timer.new()
	poll.wait_time = POLL_S
	poll.autostart = true
	poll.timeout.connect(refresh)
	add_child(poll)

func _process(delta: float) -> void:
	visible = not is_driving.call()
	if not visible or _left_s <= 0.0:
		return
	_left_s -= delta
	if _left_s <= 0.0:
		for notice in _notices:
			notice.show_text("")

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
	_left_s = HOLD_S
	for notice in _notices:
		notice.show_text("")
	for i in _notices.size():
		if lines[i] != "":
			_notices[i].place(_free_row())
			_notices[i].show_text(lines[i])

## The lines shown now, the empty ones left out.
func texts() -> PackedStringArray:
	var lines := PackedStringArray()
	for notice in _notices:
		if notice.text() != "":
			lines.append(notice.text())
	return lines

# The topmost HUD row under the menu bar that no other notice stands in.
func _free_row() -> int:
	var taken := {}
	for notice in get_tree().get_nodes_in_group(GridlockNotice.GROUP):
		if notice.visible:
			taken[notice.row] = true
	var row := 1
	while taken.has(row):
		row += 1
	return row

# The numbers, from the bridge.
func _read() -> Dictionary:
	return {}

# The two lines for `_warnings`, empty for none.
func _lines(_warnings: Dictionary) -> PackedStringArray:
	return PackedStringArray(["", ""])
