# SPDX-License-Identifier: GPL-3.0-or-later

## What each graphics level draws (`RENDER-134`, docs/terrain.md "The graphics levels"): how far trees,
## small details and shadows reach and how the lakes are mirrored. High is the authored picture; the
## constants of the renderers stand for it. The choices themselves are GameSettings' (`KEY_TREES`,
## `KEY_DETAILS`, `KEY_WATER`, `KEY_SHADOW_QUALITY`); a renderer asks here when it starts and again when
## Options applies them (the `graphics_settings` group), never per plant or patch.
extends RefCounted

const GameSettings := preload("res://scripts/core/game_settings.gd")

enum { LOW, MEDIUM, HIGH, ULTRA }
const NAMES: Array[String] = ["Low", "Medium", "High", "Ultra"]
## What the top choice reads when the others are not one level's.
const CUSTOM := 4

## Where the last tree has handed over from its model to its flat picture, and where the last flat one
## ends, by level, metres. The ground's far canopy stands in from there on.
const TREE_NEAR_M: Array[float] = [100.0, 150.0, 200.0, 400.0]
const TREE_FAR_M: Array[float] = [2500.0, 3500.0, 4500.0, 8000.0]
## Bushes and rocks. Never none: those the player placed are among them.
const BUSH_M: Array[float] = [150.0, 280.0, 420.0, 800.0]
## The forest floor's patches: where they begin and end to fade. High's is as the scatter of a
## scanned-forest renderer draws its sub-2 m plants, to 220 m plus 130 m per metre of height, the last
## fifth dissolving: the floor's patches stand under 0.4 m.
const FLOOR_END_M: Array[Vector2] = [
	Vector2(66.0, 88.0), Vector2(130.0, 165.0), Vector2(216.0, 270.0), Vector2(330.0, 420.0)]
## Where the forest floor's single plants have given way to its patches, flat pictures of a few square
## metres. At most the ring of single plants (understory_floor.gd FLOOR_FADE_M), hence Ultra as High.
const FLOOR_PLANTS_M: Array[float] = [40.0, 64.0, 80.0, 80.0]
## The outer grass; 0 for none. At most half a terrain patch (grass.gd).
const GRASS_M: Array[float] = [0.0, 100.0, 150.0, 250.0]
## The bedrock slabs; 0 for none.
const SLAB_M: Array[float] = [0.0, 2000.0, 4000.0, 8000.0]
## Lakes mirrored at once.
const MIRRORS: Array[int] = [0, 1, 2, 2]
## The sun's shadows.
const SHADOW_M: Array[float] = [150.0, 250.0, 420.0, 800.0]


## The level a stored `key` chooses.
static func level_of(key: String) -> int:
	return GameSettings.get_level(key)


static func tree_near_m() -> float:
	return TREE_NEAR_M[level_of(GameSettings.KEY_TREES)]


static func tree_far_m() -> float:
	return TREE_FAR_M[level_of(GameSettings.KEY_TREES)]


static func bush_range_m() -> float:
	return BUSH_M[level_of(GameSettings.KEY_DETAILS)]


static func floor_end_m() -> Vector2:
	return FLOOR_END_M[level_of(GameSettings.KEY_DETAILS)]


static func floor_plants_m() -> float:
	return FLOOR_PLANTS_M[level_of(GameSettings.KEY_DETAILS)]


static func grass_range_m() -> float:
	return GRASS_M[level_of(GameSettings.KEY_DETAILS)]


static func slab_range_m() -> float:
	return SLAB_M[level_of(GameSettings.KEY_DETAILS)]


static func mirror_count() -> int:
	return MIRRORS[level_of(GameSettings.KEY_WATER)]


## Whether two mirrors may rest by turns; below Ultra they do.
static func mirrors_take_turns() -> bool:
	return level_of(GameSettings.KEY_WATER) < ULTRA


static func shadow_range_m() -> float:
	return SHADOW_M[GameSettings.SHADOW_QUALITY_CHOICES.find(GameSettings.get_shadow_quality())]


## What `level` chooses, by settings key.
static func preset(level: int) -> Dictionary:
	return {
		GameSettings.KEY_TREES: level,
		GameSettings.KEY_DETAILS: level,
		GameSettings.KEY_WATER: level,
		GameSettings.KEY_SHADOW_QUALITY: GameSettings.SHADOW_QUALITY_CHOICES[level],
		GameSettings.KEY_BUILDING_LOD_QUALITY: [0, 1, 1, 2][level],
		GameSettings.KEY_CONTACT_SHADOWS: level > LOW,
	}


## The level whose preset `values` hold, CUSTOM for none.
static func level_in(values: Dictionary) -> int:
	for level in NAMES.size():
		var wanted := preset(level)
		if wanted.keys().all(func(key: String) -> bool: return values.get(key) == wanted[key]):
			return level
	return CUSTOM
