# SPDX-License-Identifier: GPL-3.0-or-later

## The word when Ctrl+Z or Ctrl+Shift+Z is refused (round X1, `docs/parcels.md` 19.27): the input
## manager calls `watch` after queuing an undo or a redo; until the simulation thread answers, the
## notice reads the answer once a frame (`take_undo_answer`, which never takes the core), then stops.
## A refusal's line, worded in Rust, shows for `HOLD_S` on the HUD's warning plate (the gridlock
## notice's, one row under the stranded-walker notice); a done undo, or nothing to undo, shows
## nothing. A view only: Rust decides whether and why.
##
## Rust methods called: take_undo_answer()
extends CanvasLayer

const GridlockNotice = preload("res://scripts/ui/gridlock_notice.gd")
## Seconds a refusal stays on the screen.
const HOLD_S := 4.0
## The HUD row: under the gridlock (0) and stranded-walker (1) notices.
const ROW := 2

var simulation_node: Node
## Refusals shown since the start, and the last one's line: for tests.
var shown_count := 0
var last_text := ""

var _notice: Control
var _hold := Timer.new()

func _ready() -> void:
	_notice = GridlockNotice.new()
	_notice.row = ROW
	add_child(_notice)
	_hold.one_shot = true
	_hold.timeout.connect(func(): _notice.show_text(""))
	add_child(_hold)
	set_process(false)

## Reads the answer of the undo or redo just queued, a frame at a time until it comes.
func watch() -> void:
	set_process(simulation_node != null)

func _process(_delta: float) -> void:
	var answer: Dictionary = simulation_node.take_undo_answer()
	if bool(answer.get("pending", false)):
		return
	set_process(false)
	if bool(answer.get("refused", false)):
		show_line(str(answer.get("reason", "")))

## Shows one line for `HOLD_S`: a refusal's, or what a load left out of its save.
func show_line(line: String) -> void:
	last_text = line
	shown_count += 1
	_notice.show_text(line)
	_hold.start(HOLD_S)

## The line shown now, empty when none.
func text() -> String:
	return _notice.text()
