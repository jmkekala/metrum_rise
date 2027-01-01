# SPDX-License-Identifier: GPL-3.0-or-later

## Far cards yield only to published land and water levels, including negative keys.
extends SceneTree

const Floor := preload("res://scripts/renderers/understory_floor.gd")

class Heights:
	extends Node
	var reads := 0
	## The layouts' stand-in: what each number hands over, the ones dropped, and the ground's revision.
	var layouts := {}
	var asked := 0
	var dropped: Array[int] = []
	var revision := 5

	func request_floor_layout(_key: Vector2i, _band: int, _drawn: Dictionary) -> int:
		asked += 1
		return asked

	func take_floor_layout(serial: int) -> Dictionary:
		return layouts.get(serial, {})

	func cancel_floor_layout(serial: int) -> void:
		dropped.append(serial)

	func get_floor_revision(_origin: Vector2, span: float) -> int:
		return revision if span > 2.0 * Floor.FIELD_REACH_M else 1

	func get_biome_map_installed_revision() -> int:
		return 1

	func get_biome_generation(_origin: Vector2, span: float) -> int:
		return 3 if span <= Floor.FAR_CHUNK_M else 8

	func get_floor_ceiling(origin: Vector2, _span: float) -> float:
		reads += 1
		return 95.0 if origin.x < 0 else 0.0

func _initialize() -> void:
	var draw := Floor.RangedDraw.new()
	draw.roots = AABB(Vector3(-2, 0, -2), Vector3(4, 3, 4))
	draw.end_squared = 144.0
	draw.update_range(Vector3(0, 16, 0))
	assert(not draw.visible)
	draw.update_range(Vector3(1, 15, 1))
	assert(draw.visible)
	draw.free()
	var floor_node := Floor.new()
	var heights := Heights.new()
	floor_node._sim = heights
	var parent := Vector2i(-1, -1)
	assert(Floor.FAR_CHUNK_M == 4 * Floor.CHUNK_M)
	assert(floor_node._child_progress(parent, true) == Vector4.ZERO)
	var chunk := Floor.Chunk.new()
	floor_node._chunks[Vector2i(-1, -1)] = chunk
	assert(floor_node._child_progress(parent, false) == Vector4.ZERO)
	assert(floor_node._child_progress(parent, true).w == 4 << 12)
	chunk.individuals = true
	chunk.progress = 1
	chunk.previous_water = true
	assert(floor_node._child_progress(parent, false).w == 1 << 12)
	assert(floor_node._child_progress(parent, true).w == 4 << 12)
	for frame in 3:
		floor_node._advance_fades()
	assert(floor_node._child_progress(parent, false).w == 4 << 12)
	chunk.previous_land = true
	chunk.individuals = false
	chunk.progress = 2
	assert(floor_node._child_progress(parent, false).w == 10 << 12)
	chunk.progress = Floor.FADE_STEPS
	assert(floor_node._child_progress(parent, false) == Vector4.ZERO)
	var soil := MeshInstance3D.new()
	chunk.retiring_duff = soil
	chunk.soil_step = 0
	for frame in Floor.FADE_STEPS:
		assert(soil.visible)
		floor_node._advance_fades()
	assert(not soil.visible and chunk.retiring_duff == null)
	soil.free()
	# A stale draw stays live and precedes a closer missing chunk on both grids.
	var missing := Vector2i.ZERO
	var edited := Vector2i(-1, -1)
	var eye := Vector2(8, 8)
	assert(floor_node._chunk_distance(edited, eye, 101) < Floor.SMALL_SWITCH_M + 1.0)
	assert(floor_node._chunk_distance(missing, eye, 101) > Floor.REDUCED_M)
	assert(floor_node._next_chunk({missing: 0, edited: 1}, eye, 0) == edited)
	assert(heights.reads == 2)
	assert(not floor_node._needs_full(edited, eye, 101))
	assert(floor_node._needs_full(edited, Vector2.ZERO, 101))
	var reads := heights.reads
	assert(floor_node._needs_full(edited, Vector2.ZERO, 101))
	assert(heights.reads == reads)
	# A chunk left behind holds finer levels than it needs: it waits for every chunk that lacks
	# something, then trims, and a chunk already at its level asks for nothing.
	chunk.level = 0
	assert(floor_node._only_trims(edited, {edited: 1}))
	assert(floor_node._next_chunk({missing: 4, edited: 1}, Vector2(-1, -1), 0) == missing)
	assert(floor_node._next_chunk({edited: 1}, eye, 0) == edited)
	assert(not floor_node._only_trims(edited, {edited: 0}))
	assert(floor_node._next_chunk({edited: 0}, eye, 0) == Vector2i(1 << 30, 0))
	chunk.level = 1
	assert(not floor_node._only_trims(edited, {edited: 0}))
	assert(floor_node._next_chunk({edited: 0}, eye, 0) == edited)
	chunk.level = -1
	assert(not floor_node._only_trims(edited, {edited: 1}))
	# A local block may still be on its third write after 100 edits elsewhere.
	floor_node._biome_installed = 1
	floor_node._stamp = 101
	floor_node._far[edited] = {"revision": 100, "soil_generation": 2, "biome": 7}
	chunk.soil_generation = 2
	floor_node._check_biome(100)
	assert(chunk.stale_cover and floor_node._far[edited].paint == 101)
	floor_node._stamp = 2
	floor_node._far[edited] = {"revision": 1, "node": null, "land": null, "water": null}
	assert(floor_node._next_far({missing: 0.0, edited: 50.0}) == edited)
	var staged := {"revision": 2, "progress": 0, "node": null, "outgoing": null, "land": null, "water": null}
	floor_node._far[edited] = staged
	floor_node._paint_pending = true
	floor_node._advance_fades()
	assert(staged.progress == 0)
	floor_node._paint_pending = false
	floor_node._advance_fades()
	assert(staged.progress == 1)
	staged.progress = 0
	floor_node._paint_pending = true
	floor_node._stamp = 3
	floor_node._advance_fades()
	assert(staged.progress == 1)
	floor_node.rebuild_from_simulation_state()
	assert(floor_node._far.is_empty() and floor_node._stamp == -1)
	assert(floor_node._child_progress(parent, true) == Vector4.ZERO)
	# A build under way serves its chunk, near and far apart, until it is thrown away.
	var job := Floor.Job.new()
	job.key = missing
	floor_node._jobs = [job] as Array[Floor.Job]
	assert(floor_node._under_way(missing, false) and not floor_node._under_way(missing, true))
	assert(floor_node._next_chunk({missing: 0}, eye, 0) == Vector2i(1 << 30, 0))
	floor_node._drop_jobs()
	assert(job.stale and floor_node._next_chunk({missing: 0}, eye, 0) == missing)
	floor_node._jobs.clear()
	_check_layouts(floor_node, heights)
	heights.free()
	floor_node.free()
	quit()

# Chunks are published in the order they were asked for, edited ones first, without holding the frame
# for a late one; a chunk whose world changed meanwhile is dropped. The far chunks here have no cards.
func _check_layouts(floor_node: Node3D, sim: Heights) -> void:
	var jobs: Array = floor_node._jobs
	var now := Time.get_ticks_usec()
	var keys := func() -> Array: return jobs.map(func(job): return job.key.x)
	floor_node._frame_budget_us = 1 << 40
	for x in 5:
		floor_node._ask(Vector2i(x, 0), 0, true, false)
	assert(sim.asked == 5 and jobs.size() == 5)
	assert(floor_node._under_way(Vector2i(4, 0), true) and not floor_node._under_way(Vector2i(4, 0), false))
	assert(not floor_node._take_layouts(now, {}) and jobs.size() == 5)
	var laid := func(wet: bool) -> Dictionary:
		var cover := PackedByteArray()
		cover.resize(65 * 65 * 2)
		return {"wet": wet, "land": PackedFloat32Array(), "water": PackedFloat32Array(), "cover": cover}
	# The first is late: nothing overtakes it, but one that nobody needs goes at once.
	sim.layouts = {2: {"gone": true}, 3: laid.call(true), 4: laid.call(true), 5: laid.call(false)}
	jobs[3].stale = true
	assert(not floor_node._take_layouts(now, {}))
	assert(keys.call() == [0, 1, 2, 4] and sim.dropped == [4] and floor_node._far.is_empty())
	# The second went with its world. The third proves wet, and the water within reach changed after
	# it was asked for.
	sim.layouts[1] = laid.call(true)
	sim.revision = 6
	jobs[0].wet_revision = 6
	assert(floor_node._take_layouts(now, {}))
	assert(jobs.is_empty() and floor_node._far.keys() == [Vector2i(0, 0), Vector2i(4, 0)])
	assert(floor_node._far[Vector2i(0, 0)].ground == 6)
	# Edited chunks go ahead of the others, in their own order, and a spent budget publishes none.
	floor_node._ask(Vector2i(6, 0), 0, true, false)
	floor_node._ask(Vector2i(7, 0), 0, true, true)
	floor_node._ask(Vector2i(8, 0), 0, true, true)
	assert(keys.call() == [7, 8, 6])
	sim.layouts = {6: laid.call(false), 7: laid.call(false), 8: laid.call(false)}
	floor_node._frame_budget_us = 0
	assert(not floor_node._take_layouts(now, {}) and jobs.size() == 3)
	floor_node._frame_budget_us = 1 << 40
	sim.layouts.erase(8)
	assert(floor_node._take_layouts(now, {}) and keys.call() == [8, 6])
	floor_node._drop_jobs()
	assert(floor_node._take_layouts(now, {}) == false and jobs.is_empty() and sim.dropped == [4, 6, 8])
