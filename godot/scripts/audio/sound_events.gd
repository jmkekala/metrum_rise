# SPDX-License-Identifier: GPL-3.0-or-later

## Static access to the `Sound` autoload (`SOUND-01`) for scripts that may be compiled before
## autoloads exist (tools preloaded by a test's SceneTree script cannot name `Sound`). Each call
## finds the autoload at /root/Sound and does nothing when it is not there.
extends RefCounted

static func play(id: String) -> void:
	var sound := _sound()
	if sound != null:
		sound.play(id)

## What is pressed like a button and is none: the click of one, unless the press has a sound of its own.
static func pressed() -> void:
	var sound := _sound()
	if sound != null:
		sound.pressed()

static func play_at(id: String, position: Vector3) -> void:
	var sound := _sound()
	if sound != null:
		sound.play_at(id, position)

static func play_at_pointer(id: String) -> void:
	var sound := _sound()
	if sound != null:
		sound.play_at_pointer(id)

## The ground height under the pointer (the focus height), for an event at a known x and z.
static func pointer_height() -> float:
	var sound := _sound()
	return sound.pointer_ground().y if sound != null else 0.0

static func _sound() -> Node:
	var tree := Engine.get_main_loop() as SceneTree
	return tree.root.get_node_or_null("Sound") if tree != null else null
