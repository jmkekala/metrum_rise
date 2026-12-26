# SPDX-License-Identifier: GPL-3.0-or-later

## A road type in words and figures, for every view that lists or edits types: its description,
## tooltip, picker line and cost, and the values an in-place edit sends. Rust gives the figures
## (`get_road_types`, `check_road_layout`, `get_edge_cross_section`).
extends RefCounted

const MedianControls = preload("res://scripts/ui/median_controls.gd")

## Rust's sidewalk side codes (`ROAD-107`), in a road's forward direction: a road type's and a
## road's `sidewalks`, and what the road tool and an in-place edit send.
const SIDEWALKS_NONE := 0
const SIDEWALK_LEFT := 1
const SIDEWALK_RIGHT := 2
const SIDEWALKS_BOTH := 3

## Cross-section attributes for Road Properties. A walkway carries its own width and no sidewalk;
## the last two are Rust's cycling side code (`ROAD-150`) and surface code: 1 gravel (`ROAD-148`), 0 paved.
static func tool_attributes(type: Dictionary, speeds: Dictionary) -> Array:
	var zoning := bool(type.get("zoning", true))
	var lights := bool(type.get("street_lights", true))
	if is_walkway(type):
		return [int(speeds.get("default_kmh", 50)), 0, zoning, lights, PackedFloat32Array(),
			PackedFloat32Array([type["footpath_width_m"]]), int(type.get("cycling", 0)), 0]
	return [int(type.get("speed_kmh", 0)), int(type.get("sidewalks", SIDEWALKS_BOTH)), zoning, lights,
		sidewalk_width_pair(type), PackedFloat32Array(), int(type.get("cycling", 0)),
		int(bool(type.get("gravel", false)))]

## Widths including the kerb, in the Rust bridge's left/right order.
static func sidewalk_width_pair(section: Dictionary) -> PackedFloat32Array:
	return PackedFloat32Array([section.get("sidewalk_left_m", 1.5), section.get("sidewalk_right_m", 1.5)])

## Whether `type` has no car lane.
static func is_walkway(type: Dictionary) -> bool:
	return int(type.get("fwd_lanes", 0)) + int(type.get("bkw_lanes", 0)) == 0

# Kerbside parking (`PARK-05`) by Rust's code: bit 0 the left kerb, bit 1 the right.
const PARKING_TEXT: Array[String] = ["", ", parking left", ", parking right", ", parking both sides"]
# Sidewalks with a cycling half (`ROAD-150`), by the same bits.
const CYCLING_TEXT: Array[String] = ["", ", cycling left", ", cycling right", ", cycling both sides"]

## "2 + 2 lanes, Grass 3.0 m, parking both sides, 100 km/h, no sidewalks, no street lights,
## 17.0 m wide" ("sidewalk on the left" or "... right" for a road with one; or "Footpath, 2.0 m
## wide") from Rust's figures for a `get_road_types` entry, a
## `check_road_layout` verdict or a road's `get_edge_cross_section`; `with_width` false leaves
## the width out, `with_speed` false the speed (shown as its sign instead). A footpath has no speed.
static func describe(type: Dictionary, with_width: bool = true, with_speed: bool = true) -> String:
	var fwd := int(type.get("fwd_lanes", 0))
	var bkw := int(type.get("bkw_lanes", 0))
	var cycling := int(type.get("cycling", 0)) & 3
	var path := "Walking and cycling path" if cycling > 0 else "Footpath"
	var text := path if fwd + bkw == 0 else "%d + %d lanes" % [fwd, bkw]
	var style := int(type.get("median_style", 0))
	if style > 0 and style < MedianControls.MEDIAN_STYLE_NAMES.size():
		text += ", %s %.1f m" % [MedianControls.MEDIAN_STYLE_NAMES[style], float(type.get("median_width", 0.0))]
	text += PARKING_TEXT[int(type.get("parking", 0)) & 3]
	var pockets: Dictionary = type.get("pockets", {})
	var turns := ("↰" if bool(pockets.get("left", false)) else "") + ("↱" if bool(pockets.get("right", false)) else "")
	if fwd + bkw > 0 and not turns.is_empty():
		text += ", turn pockets %s %d m" % [turns, int(pockets.get("body_m", 0.0))]
	if fwd + bkw > 0:
		if with_speed and int(type.get("speed_kmh", 0)) > 0:
			text += ", %d km/h" % int(type.get("speed_kmh", 0))
		text += _sidewalk_text(int(type.get("sidewalks", SIDEWALKS_BOTH))) + CYCLING_TEXT[cycling]
	if not bool(type.get("street_lights", true)):
		text += ", no street lights"
	if with_width:
		text += ", %.1f m wide" % float(type.get("total_m", 0.0))
	return text

# A car road's sidewalks in a description; both sides, the usual case, go unsaid.
static func _sidewalk_text(sides: int) -> String:
	match sides:
		SIDEWALKS_NONE:
			return ", no sidewalks"
		SIDEWALK_LEFT:
			return ", sidewalk on the left"
		SIDEWALK_RIGHT:
			return ", sidewalk on the right"
	return ""

## Rust's cost of a type per metre on the ground, "15 / m, upkeep 0.10 / m / day", from its
## `build_per_m` and `upkeep_per_m_day` (`get_road_types`, `check_road_layout`).
static func cost_text(type: Dictionary) -> String:
	var values := cost_values(type)
	return "%s / m, upkeep %s / m / day" % [values[0], values[1]]

## Rust's build cost per metre and upkeep per metre and day of `type` (or a layout check), as
## shown: "15" and "0.10".
static func cost_values(type: Dictionary) -> PackedStringArray:
	return PackedStringArray([
		_decimals(float(type.get("build_per_m", 0.0)), 2, 0),
		_decimals(float(type.get("upkeep_per_m_day", 0.0)), 3, 2),
	])

# `value` with at most `most` decimals, trailing zeros dropped down to `least`: 15, 19.2, 3.75;
# 0.10, 0.128, 0.025.
static func _decimals(value: float, most: int, least: int) -> String:
	var text := String("%." + str(most) + "f") % value
	var dot := text.find(".")
	var keep := text.length()
	while keep > dot + 1 + least and text[keep - 1] == "0":
		keep -= 1
	if keep == dot + 1:
		keep = dot
	return text.substr(0, keep)

## A type's tooltip: its description, "No zoning" when it builds no lots, by its flag or for want
## of a sidewalk (`ROAD-109`), the one side a one-sided road builds on, and its cost.
static func tooltip(type: Dictionary) -> String:
	var text := describe(type)
	var car_road := int(type.get("fwd_lanes", 0)) + int(type.get("bkw_lanes", 0)) > 0
	var sides := int(type.get("sidewalks", SIDEWALKS_BOTH))
	if not bool(type.get("zoning", true)) or (car_road and sides == SIDEWALKS_NONE):
		text += "\nNo zoning: nothing is built along it"
	elif car_road and sides != SIDEWALKS_BOTH:
		text += "\nBuildings on the sidewalk side only"
	return text + "\n" + cost_text(type)

## A type's line in a picker: "4-Lane Road (50 km/h, 27 / m)", "Walkway (3.75 / m)".
static func picker_text(type: Dictionary) -> String:
	var cost := "%s / m" % _decimals(float(type.get("build_per_m", 0.0)), 2, 0)
	var speed := int(type.get("speed_kmh", 0))
	if speed > 0:
		cost = "%d km/h, %s" % [speed, cost]
	return "%s (%s)" % [String(type.get("name", "")), cost]
