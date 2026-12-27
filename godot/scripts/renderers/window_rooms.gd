# SPDX-License-Identifier: GPL-3.0-or-later

## Tells `window_rooms.gdshaderinc` which window a point of a building's mesh lies in. Every window
## is modelled as faces of its own, joined to nothing else, so each joined group of triangles gets
## its rectangle in CUSTOM0: its middle along the wall and up, its width and its height, in metres
## of the building's own frame. Every tier models a window at the same place, so a window keeps its
## room, light and curtains when the tier changes. Nothing is authored for it.
extends RefCounted

const FORMAT := Mesh.ARRAY_CUSTOM_RGBA_FLOAT << Mesh.ARRAY_FORMAT_CUSTOM0_SHIFT

## Writes the rectangles into a triangle surface's `arrays`; false where it has no normals or
## indices to read them from. O(triangles).
static func bake(arrays: Array) -> bool:
	if not (arrays[Mesh.ARRAY_INDEX] is PackedInt32Array and arrays[Mesh.ARRAY_NORMAL] is PackedVector3Array):
		return false
	var vertices: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
	var normals: PackedVector3Array = arrays[Mesh.ARRAY_NORMAL]
	var indices: PackedInt32Array = arrays[Mesh.ARRAY_INDEX]
	var parent := PackedInt32Array(range(vertices.size()))
	for i in range(0, indices.size(), 3):
		var a := indices[i]
		while parent[a] != a:
			parent[a] = parent[parent[a]]
			a = parent[a]
		for k in 2:
			var b := indices[i + 1 + k]
			while parent[b] != b:
				parent[b] = parent[parent[b]]
				b = parent[b]
			# The lower index stays the root, so the walk below meets a root before its members.
			if b < a:
				parent[a] = b
				a = b
			else:
				parent[b] = a
	var count := vertices.size()
	var along := PackedVector3Array()
	var low := PackedVector2Array()
	var high := PackedVector2Array()
	along.resize(count)
	low.resize(count)
	high.resize(count)
	for i in count:
		var top := parent[i]
		while parent[top] != top:
			top = parent[top]
		parent[i] = top
		if top == i:
			# window_rooms.gdshaderinc measures along the wall the same way.
			along[i] = Vector3.UP.cross(normals[i]).normalized()
			low[i] = Vector2(INF, INF)
			high[i] = Vector2(-INF, -INF)
		var at := Vector2(vertices[i].dot(along[top]), vertices[i].y)
		low[top] = low[top].min(at)
		high[top] = high[top].max(at)
	var windows := PackedFloat32Array()
	windows.resize(count * 4)
	for i in count:
		var top := parent[i]
		var middle := (low[top] + high[top]) * 0.5
		var size := high[top] - low[top]
		windows[i * 4] = middle.x
		windows[i * 4 + 1] = middle.y
		windows[i * 4 + 2] = size.x
		windows[i * 4 + 3] = size.y
	arrays[Mesh.ARRAY_CUSTOM0] = windows
	return true
