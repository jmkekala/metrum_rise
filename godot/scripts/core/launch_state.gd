# SPDX-License-Identifier: GPL-3.0-or-later

## Autoload launch handoff state for scene-to-scene gameplay startup.
## Stores the next requested world/save selection so gameplay only opens after
## the player explicitly chooses content from the main menu.
extends Node

var pending_world_definition_path := ""
var pending_save_path := ""
# Vegetation parameters chosen in the new-game dialog, keyed as the Rust config fields are.
var pending_vegetation := {}
# A benchmark launched through the menu (`METRUM_STREAM_MENU_DWELL_S`, `RENDER-43`): seconds
# from the launch the menu shows before the benchmark's world scene; negative without one.
var benchmark_menu_dwell_s := -1.0
# Its prewarm's start and the menu's exit, milliseconds from the launch (the benchmark's report).
var benchmark_menu_ms := [-1, -1]
# What the benchmark's menu saw (`RENDER-43`): its longest frame and frame count until its exit,
# and its prewarm's report (`menu_pipeline_prewarm.gd`).
var benchmark_menu := {}

# Set on a player's own launch with a display (launch_router.gd): the main menu may open its
# download window (`TOOLS-85`), and clears this when it has asked. A test, a benchmark and an
# editor never set it.
var offer_packs := false

# A gameplay request the world scene could not start, for the main menu to show where the
# player chose it: "kind" ("save" or "world") and "message" (Rust's refusal); empty without one.
var refusal := {}

func queue_new_game(world_definition_path: String, vegetation: Dictionary) -> void:
	pending_world_definition_path = world_definition_path
	pending_vegetation = vegetation.duplicate()
	pending_save_path = ""

func queue_load_game(save_path: String) -> void:
	pending_save_path = save_path
	pending_world_definition_path = ""

func clear_pending_gameplay_request() -> void:
	pending_world_definition_path = ""
	pending_save_path = ""
	pending_vegetation = {}

func has_pending_gameplay_request() -> bool:
	return not pending_world_definition_path.is_empty() or not pending_save_path.is_empty()

func note_refusal(kind: String, message: String) -> void:
	refusal = {"kind": kind, "message": message}

## The refusal noted since the menu last showed one, cleared; empty without one.
func take_refusal() -> Dictionary:
	var taken := refusal
	refusal = {}
	return taken

func consume_pending_gameplay_request() -> Dictionary:
	var payload := {
		"world_definition_path": pending_world_definition_path,
		"save_path": pending_save_path,
		"vegetation": pending_vegetation.duplicate(),
	}
	clear_pending_gameplay_request()
	return payload
