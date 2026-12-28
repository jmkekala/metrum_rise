# SPDX-License-Identifier: GPL-3.0-or-later

## When the city's phone rings (docs/ui.md "The city's phone"): for a new kind of thing to do, and for
## somebody else who died, seldom enough that it never nags. Time is handed in, in seconds.
extends RefCounted

## What never rings: wishes, which can wait until the player looks.
const SILENT: Array[String] = ["lots", "shops"]
## Between any two rings, and between two for the same kind.
const APART_S := 60.0
const AGAIN_S := 600.0
## After a city is loaded.
const SETTLE_S := 10.0

## The kinds with something new when it last heard, rung for or not; no wishes.
var fresh: Array[String] = []

# What the player was told of or could have seen: the kind, and who of it.
var _known := {}
var _rang := {}
var _last_s := -INF
var _quiet_until_s := 0.0


## A city was loaded: what it has to do already does not ring.
func settle(now_s: float) -> void:
	_known.clear()
	fresh.clear()
	_quiet_until_s = now_s + SETTLE_S


## The kind to ring for now that `rows` are there, or "". What comes while it may not ring is not
## made up for later; only what comes within a minute of another ring waits for that to pass.
func hear(rows: Array[Dictionary], may_ring: bool, now_s: float) -> String:
	var ringing := ""
	var known := {}
	fresh.clear()
	for row in rows:
		var kind: String = row["kind"]
		var who: Array = row.get("who", [])
		var had: Variant = _known.get(kind)
		var is_new := had == null or who.any(func(one: Variant) -> bool: return one not in had)
		known[kind] = who
		if is_new and kind not in SILENT and now_s >= _quiet_until_s:
			fresh.append(kind)
		if not is_new or kind in SILENT or not may_ring or now_s < _quiet_until_s \
				or now_s - _rang.get(kind, -INF) < AGAIN_S:
			continue
		if now_s - _last_s < APART_S:
			known.erase(kind)
			if had != null:
				known[kind] = had
			continue
		_rang[kind] = now_s
		if ringing.is_empty():
			ringing = kind
	_known = known
	if not ringing.is_empty():
		_last_s = now_s
	return ringing
