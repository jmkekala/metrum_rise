# SPDX-License-Identifier: GPL-3.0-or-later

## What stops the driven car (docs/vehicles.md "Drive mode"): buildings, trees, rocks, hedges,
## fences, yard props, garbage bins, what stands on a construction site, lamp posts and other cars are solid; road signs and marker posts are knocked over.
## Outlines seen from above, read once per CELL_M square as the car comes near and kept for the
## drive. One square is read a frame; a test costs the shapes in the squares under the car.
##
## Rust methods called: get_building_part_rows(), get_decorative_tree_patch(),
## get_vegetation_hedge_runs(), get_lot_fences(), get_lot_fence_catalogue(), nearest_agent_rows()
extends RefCounted

const TreeSpecies := preload("res://scripts/renderers/tree_species.gd")
const Vegetation := preload("res://scripts/renderers/vegetation.gd")
const VehicleResources := preload("res://scripts/renderers/vehicle_resources.gd")
const RoadSigns := preload("res://scripts/renderers/road_signs.gd")
const SitePeople := preload("res://scripts/renderers/site_people.gd")
const GarbageBins := preload("res://scripts/renderers/garbage_bins.gd")

const CELL_M := 32.0
# The chunks of get_lot_fences().
const FENCE_CHUNK_M := 512.0
# The chunks of get_building_part_rows(), which holds a building where its middle is, and how far
# from there a part can reach.
const BUILDING_CHUNK_M := 512.0
const PART_REACH_M := 120.0
# The height above a building's ground at which its walls are read.
const BUMPER_M := 0.6
# Walls are kept in squares this size; no vehicle is wider than twice the reach.
const WALL_CELL_M := 4.0
const WALL_REACH_M := 1.6
# Building walls are read this far round the car, for the echo of a drive.
const WALLS_AHEAD_M := 96.0
# Out there a square may take several steps of this long each.
const AHEAD_US := 1500
const TRUNK_RADIUS_M := 0.22
const ROCK_RADIUS_M := 0.5
const STUMP_RADIUS_M := 0.24
# Half the length and thickness of each fallen trunk.
const TRUNK_HALVES_M: Array[Vector2] = [Vector2(4.7, 0.14), Vector2(3.5, 0.15), Vector2(2.5, 0.11)]
# A plant's pin in its code, less the fixed-look flag; 0 is a plant that names no model.
const PIN_MASK := 0x7F
const LAMP_RADIUS_M := 0.12
const SIGN_RADIUS_M := 0.1
const SIGN_M := 2.6
const HEDGE_HALF_WIDTH_M := 0.45
# A thing lower than this is driven over.
const LOWEST_M := 0.35
# Codes from here on are yard props, below it a fence's own pieces (lot_fences.rs).
const YARD_PROP_CODE := 16
# A shape this far above or below the car is on another level.
const LEVEL_M := 3.0
# Nothing grows higher; and a tree's height where the renderer's own is not known.
const TREETOPS_M := 34.0
const TREE_M := 14.0
# A roof is looked for this far down.
const ROOFS_M := 400.0
# Trees in the nine squares round the car that make it a forest.
const FOREST_TREES := 150.0
# With fewer in a square of its own, forest soil is open grass.
const STAND_TREES := 4
# Other cars are read this far round the car, and one moves less than this in a frame.
const CARS_M := 22.0
const CARS_AT_MOST := 16
const CAR_STEP_M := 3.0
# The chunks of parked_cars.gd.
const PARKED_CHUNK_M := 512.0


## An outline from above: a polygon, or a circle round `centre` when `points` is empty.
class Shape:
	var points := PackedVector2Array()
	var centre := Vector2.ZERO
	var reach := 0.0
	var base_y := 0.0
	# A tree's height; 0 for everything else.
	var tall := 0.0
	# A road sign: its chunk, kind and place among the chunk's signs of that kind.
	var sign_at: Array = []
	# How high that sign or marker post stands.
	var sign_m := 0.0
	var bin_home := Vector3.INF
	var bin_pose := Vector4.INF
	var bin_turn := Vector2.ZERO
	var is_hedge := false
	# What a car hears when it runs into it (drive_sounds.gd `hit`): "pole", "rock", "wood", "wall" or a car's metal.
	var made := ""
	# A yard's metal fence: post, bay or gate.
	var is_fence := false
	# Another car, how it moves, and the look that tells it from the next.
	var is_car := false
	var velocity := Vector2.ZERO
	var kind := -1
	# As its row has it: the origin and yaw, and the look's length, width and height.
	var place := Vector3.ZERO
	var yaw := 0.0
	var size := Vector3.ZERO


## A building part waiting for the car to come near.
class Part:
	var mesh: ArrayMesh
	var pose := Transform3D.IDENTITY
	var into := Transform3D.IDENTITY
	var base_y := 0.0
	var placed := false
	var triangles: TriangleMesh


## What the player left standing, solid as the city's cars are.
var left_behind: Array[Shape] = []
## The city's people near the player on foot or on the scooter (city_people.gd); none for a car.
var people: Array[Shape] = []
## The car standing here is not solid for the moment: it is the one that asks.
var leave_out := Vector2.INF

var simulation_node: Node
var _buildings: Node
# The building parts over each square, and the chunks they were read from.
var _parts: Dictionary[Vector2i, Array] = {}
var _part_chunks: Dictionary[Vector2i, bool] = {}
# Walls by WALL_CELL_M square: pairs of points, their y the building's ground.
var _walls: Dictionary[Vector2i, PackedVector3Array] = {}
# Each mesh's outline at a height, kept between drives.
var _outlines: Dictionary[Array, PackedVector3Array] = {}
var _triangles: Dictionary[ArrayMesh, TriangleMesh] = {}
var _wall_shape := Shape.new()
# Each tree model's height, by the plant's code.
var _heights: Dictionary[int, float] = {}
var _vegetation: Node
# The trees in each square read.
var _trees: Dictionary[Vector2i, int] = {}
# The WALL_CELL_M squares with a home's wall, and whether the building round a centre is a home.
var _home_walls: Dictionary[Vector2i, bool] = {}
var _homes: Dictionary[Vector2, bool] = {}
# The squares whose building walls are read.
var _walled: Dictionary[Vector2i, bool] = {}
var _signs: Node
# The renderers that hold the driving and the parked cars, and the big stones of the forest floor.
var _traffic: Node
var _parked: Node
var _floor: Node
var _bins: GarbageBins
var _sites: SitePeople
# The shape of each solid box of a site, by its row.
var _site_shapes: Dictionary[PackedFloat32Array, Shape] = {}
# The outline of each garbage bin come near, by where it stands, with its yaw and kind.
var _bin_shapes: Dictionary[Vector3, Shape] = {}
var _passing: Array[Vector3] = []
var _cars: Array[Shape] = []
var _lamps: Node
var _cells: Dictionary[Vector2i, Array] = {}
# Fence shapes waiting for a square not read yet, and the fence rows of chunks not read yet.
var _fences: Dictionary[Vector2i, Array] = {}
var _fence_rows: Dictionary[Vector2i, PackedFloat32Array] = {}
# Each fence piece's box, by code.
var _fence_boxes: Dictionary[int, AABB] = {}


# Only mesh cuts survive a change of placement. Re-read all live poses on entry.
var _near_rows := PackedFloat32Array()
var _near_index := 0
var _near_chunks: Array[Vector2i] = []
var _near := Vector2.ZERO
var _cuts := {}


func prepare_near(simulation: Node, tree: SceneTree, at: Vector2) -> void:
	if not simulation.has_method("get_building_part_rows"):
		return
	_buildings = tree.root.find_child("Buildings", true, false)
	if _buildings == null:
		return
	_near = at
	_near_chunks.clear()
	_near_rows = PackedFloat32Array()
	_near_index = 0
	var reach := Vector2.ONE * (PART_REACH_M + CELL_M * 2.0)
	var low := Vector2i(((at - reach) / BUILDING_CHUNK_M).floor())
	var high := Vector2i(((at + reach) / BUILDING_CHUNK_M).floor())
	for x in range(low.x, high.x + 1):
		for z in range(low.y, high.y + 1):
			_near_chunks.append(Vector2i(x, z))


func has_pending_cuts() -> bool:
	return not _near_chunks.is_empty() or not _near_rows.is_empty()


func prepare_cuts(simulation: Node, until: int) -> bool:
	while is_instance_valid(_buildings) and Time.get_ticks_usec() < until:
		if _near_index + 13 >= _near_rows.size():
			_near_rows = PackedFloat32Array()
			if _near_chunks.is_empty():
				return true
			_near_rows = simulation.get_building_part_rows(_near_chunks.pop_back())
			_near_index = 0
			continue
		var i := _near_index
		_near_index += 14
		var at := Vector2(_near_rows[i + 3], _near_rows[i + 11])
		if maxf(absf(_near.x - at.x), absf(_near.y - at.y)) > PART_REACH_M + CELL_M * 2.0:
			continue
		var mesh := _part_mesh(int(_near_rows[i + 12]))
		if mesh != null:
			var height := (_near_rows[i + 13] + BUMPER_M - _near_rows[i + 7]) / _near_rows[i + 5]
			if not _outlines.has([mesh, snappedf(height, 0.01)]) and not _cuts.has([mesh, height]):
				_cuts[[mesh, height]] = _cut(mesh, height)
	return not is_instance_valid(_buildings)


## Forgets the last drive's shapes and reads the squares round `at`.
func begin(simulation: Node, tree: SceneTree, at: Vector2) -> void:
	forget(simulation, tree)
	for x in range(-1, 2):
		for z in range(-1, 2):
			_read(_key(at) + Vector2i(x, z))
	discard_cuts()


func discard_cuts() -> void:
	_near_rows = PackedFloat32Array()
	_near_chunks.clear()
	_cuts.clear()


## Forgets every shape and reads none; `read_round` does, a square a call.
func forget(simulation: Node, tree: SceneTree) -> void:
	simulation_node = simulation
	_signs = tree.root.find_child("RoadSigns", true, false)
	_lamps = tree.root.find_child("StreetLights", true, false)
	_traffic = tree.root.find_child("Agents", true, false)
	_parked = tree.root.find_child("ParkedCars", true, false)
	_floor = tree.root.find_child("UnderstoryFloor", true, false)
	_vegetation = tree.root.find_child("Vegetation", true, false)
	_bins = tree.root.find_child("GarbageBins", true, false) as GarbageBins
	_bin_shapes.clear()
	_sites = tree.root.find_child("SitePeople", true, false) as SitePeople
	_site_shapes.clear()
	_passing.clear()
	_heights.clear()
	_cars.clear()
	people.clear()
	_buildings = tree.root.find_child("Buildings", true, false) if simulation.has_method("get_building_part_rows") else null
	_parts.clear()
	_part_chunks.clear()
	_walled.clear()
	_home_walls.clear()
	_homes.clear()
	_walls.clear()
	_trees.clear()
	_cells.clear()
	_fences.clear()
	_fence_rows.clear()
	_fence_boxes.clear()
	_find_fences(tree.root.find_child("LotFences", true, false))


## Reads the nearest square not read yet round `at` and where the car is about to be. High over the
## ground only the buildings matter.
func follow(at: Vector2, velocity: Vector2, near_ground := true) -> void:
	for centre: Vector2i in [_key(at), _key(at + velocity * 0.7)] if near_ground else []:
		for ring in 2:
			for x in range(-ring, ring + 1):
				for z in range(-ring, ring + 1):
					if not _cells.has(centre + Vector2i(x, z)):
						_read(centre + Vector2i(x, z))
						return
	if _buildings == null:
		return
	# Nothing left to run into: the walls further out, nearest first.
	var home := _key(at)
	for ring in range(2, ceili(WALLS_AHEAD_M / CELL_M) + 1):
		for x in range(-ring, ring + 1):
			for z in range(-ring, ring + 1):
				if maxi(absi(x), absi(z)) == ring and not _walled.has(home + Vector2i(x, z)):
					_read_buildings(home + Vector2i(x, z), Vector2(home + Vector2i(x, z)) * CELL_M, AHEAD_US)
					return


## Reads one more square within `reach` of `at`; true once none is left.
func read_round(at: Vector2, reach: float) -> bool:
	var low := _key(at - Vector2.ONE * reach)
	var high := _key(at + Vector2.ONE * reach)
	for x in range(low.x, high.x + 1):
		for z in range(low.y, high.y + 1):
			if not _cells.has(Vector2i(x, z)):
				_read(Vector2i(x, z))
				return false
	return true


## The first shape a circle at `at` (height `y`) overlaps: `{shape, normal, depth}`, or empty.
## Without `signs` it sees past road signs and marker posts. For someone `on_steps`, their feet at
## `y`, a wall that ends below their knees is the side of a landing, and no wall to them.
func hit(at: Vector2, radius: float, y: float, signs := true, on_steps := false) -> Dictionary:
	var walls: PackedVector3Array = _walls.get(Vector2i((at / WALL_CELL_M).floor()), PackedVector3Array())
	var beside := Vector2.ZERO
	var least := radius
	for i in range(0, walls.size(), 2):
		var a := walls[i]
		var b := walls[i + 1]
		var on_wall := Geometry2D.get_closest_point_to_segment(at, Vector2(a.x, a.z), Vector2(b.x, b.z))
		var far := at.distance_to(on_wall)
		if far < least and far > 0.001 and absf(a.y - y) < LEVEL_M and not (on_steps and _is_low(at, on_wall, y)):
			least = far
			beside = on_wall
	if least < radius:
		_wall_shape.made = "wall"
		return {"shape": _wall_shape, "normal": (at - beside) / least, "depth": radius - least}
	for shape: Shape in _cells.get(_key(at), []):
		if not signs and not shape.sign_at.is_empty():
			continue
		var contact := _touch(shape, at, radius, y)
		if not contact.is_empty():
			return contact
	if is_instance_valid(_floor):
		for stone: Vector4 in _floor.solid_stones_at(at):
			var contact := _touch(_circle(Vector2(stone.x, stone.z), stone.w, stone.y), at, radius, y)
			if not contact.is_empty():
				contact.shape.made = "rock"
				return contact
	if is_instance_valid(_bins):
		var near := _bins.solid_at(at)
		for place: Vector3 in near:
			if not _bins.is_taken(place):
				var contact := _touch(_bin(place, near[place]), at, radius, y)
				if not contact.is_empty():
					return contact
	if is_instance_valid(_sites):
		for box: PackedFloat32Array in _sites.solid_at(at):
			if not _site_shapes.has(box):
				_site_shapes[box] = _box(Vector2(box[0], box[1]), Vector2(box[2], box[3]), Vector2(box[4], box[5]), box[6])
			var contact := _touch(_site_shapes[box], at, radius, y)
			if not contact.is_empty():
				return contact
	for car in _cars:
		if car.centre.distance_to(leave_out) < 0.6:
			continue
		var contact := _touch(car, at, radius, y)
		if not contact.is_empty():
			return contact
	for shape in left_behind:
		var contact := _touch(shape, at, radius, y)
		if not contact.is_empty():
			return contact
	for shape in people:
		var contact := _touch(shape, at, radius, y)
		if not contact.is_empty():
			return contact
	return {}


# Whether nothing of a building stands at `on_wall`, seen from `at`, BUMPER_M over feet at `y`. As
# `clear_share`.
func _is_low(at: Vector2, on_wall: Vector2, y: float) -> bool:
	var past := on_wall + (on_wall - at).normalized() * 0.05
	return clear_share(Vector3(at.x, y + BUMPER_M, at.y), Vector3(past.x, y + BUMPER_M, past.y)) >= 1.0


func _bin(place: Vector3, turned: Vector2) -> Shape:
	var home := place
	var cached: Shape = _bin_shapes.get(home)
	var fall: Vector4 = _bins._falls.get(home, Vector4.INF)
	if cached and cached.bin_pose == fall and cached.bin_turn == turned:
		return cached
	var original := turned
	if fall.is_finite():
		place = Vector3(fall.x, fall.y, fall.z)
		turned.x = fall.w
	var half := GarbageBins.halves(int(turned.y), fall.is_finite())
	var ahead := Vector2(sin(turned.x), cos(turned.x))
	var shape := _box(Vector2(place.x, place.z), ahead * half.y, ahead.orthogonal() * half.x, place.y)
	shape.bin_home = home
	shape.bin_pose = fall
	shape.bin_turn = original
	_bin_shapes[home] = shape
	return shape


# One knock until the vehicle clears the bin, even when its tail is still over it.
func clear_passed_bins(at: Vector2, axis: Vector2, radius: float) -> void:
	for i in range(_passing.size() - 1, -1, -1):
		var home := _passing[i]
		var fall: Vector4 = _bins._falls.get(home, Vector4.INF)
		if not fall.is_finite():
			_passing.remove_at(i)
		elif not _bins._moving.has(home):
			var centre := Vector2(fall.x, fall.z)
			var near := Geometry2D.get_closest_point_to_segment(centre, at - axis, at + axis)
			if centre.distance_to(near) > radius + 0.91:
				_passing.remove_at(i)


func passing_bin(home: Vector3) -> bool:
	return _passing.has(home) or _bins._moving.has(home)


# Only the driven vehicle calls this. Walking shares the outline alone.
func push_bin(shape: Shape, normal: Vector2, velocity: Vector2) -> bool:
	var into := velocity.dot(normal)
	if into >= 0.0 or not _bins.push(shape.bin_home, normal * into):
		return false
	_passing.append(shape.bin_home)
	return true


## The trees whose trunks stand within `reach` of `at`, in the squares read.
func trees_round(at: Vector2, reach: float) -> Array[Shape]:
	var found: Array[Shape] = []
	var low := _key(at - Vector2.ONE * reach)
	var high := _key(at + Vector2.ONE * reach)
	for x in range(low.x, high.x + 1):
		for z in range(low.y, high.y + 1):
			for shape: Shape in _cells.get(Vector2i(x, z), []):
				if shape.tall > 0.0 and shape.centre.distance_squared_to(at) < reach * reach and not found.has(shape):
					found.append(shape)
	return found


## The highest roof, step or canopy under `from`; -INF for none. As `clear_share`.
func roof_below(from: Vector3) -> float:
	var y := -INF
	for part: Part in _parts.get(_key(Vector2(from.x, from.z)), []):
		var met := _triangles_of(part).intersect_segment(part.into * from, part.into * (from + Vector3.DOWN * ROOFS_M))
		if not met.is_empty():
			y = maxf(y, (part.pose * (met["position"] as Vector3)).y)
	return y


## The share of the way from `from` to `to` before the first building: 1 for none. O(building parts
## over the squares between), each a tree search of its triangles.
func clear_share(from: Vector3, to: Vector3) -> float:
	var share := 1.0
	var low := _key(Vector2(minf(from.x, to.x), minf(from.z, to.z)))
	var high := _key(Vector2(maxf(from.x, to.x), maxf(from.z, to.z)))
	var seen := {}
	for x in range(low.x, high.x + 1):
		for z in range(low.y, high.y + 1):
			for part: Part in _parts.get(Vector2i(x, z), []):
				if seen.has(part):
					continue
				seen[part] = true
				var met := _triangles_of(part).intersect_segment(part.into * from, part.into * to)
				if not met.is_empty():
					share = minf(share, from.distance_to(part.pose * (met["position"] as Vector3)) / from.distance_to(to))
	return share


func _triangles_of(part: Part) -> TriangleMesh:
	if part.triangles == null:
		if not _triangles.has(part.mesh):
			_triangles[part.mesh] = part.mesh.generate_triangle_mesh()
		part.triangles = _triangles[part.mesh]
	return part.triangles


func _touch(shape: Shape, at: Vector2, radius: float, y: float) -> Dictionary:
	var room := shape.reach + radius
	if absf(shape.base_y - y) > LEVEL_M or at.distance_squared_to(shape.centre) > room * room:
		return {}
	if shape.points.is_empty():
		var away := at - shape.centre
		var distance := away.length()
		return {"shape": shape, "depth": room - distance,
			"normal": away / distance if distance > 0.001 else Vector2.RIGHT}
	var nearest := Vector2.ZERO
	var best := INF
	for i in shape.points.size():
		var on := Geometry2D.get_closest_point_to_segment(
			at, shape.points[i], shape.points[(i + 1) % shape.points.size()])
		var d := at.distance_squared_to(on)
		if d < best:
			best = d
			nearest = on
	best = sqrt(best)
	var inside := Geometry2D.is_point_in_polygon(at, shape.points)
	if not inside and best >= radius:
		return {}
	var out := (nearest - at if inside else at - nearest)
	if out.length() < 0.001:
		out = at - shape.centre
	return {"shape": shape, "normal": out.normalized(), "depth": radius + best if inside else radius - best}


## The renderer of the parked cars, or null.
func parked_cars() -> Node:
	return _parked if is_instance_valid(_parked) else null


## Reads the cars near `at` as they are drawn, driving and parked, once a frame.
func see_cars(at: Vector3, delta: float) -> void:
	var before := _cars
	_cars = []
	if not simulation_node.has_method("nearest_agent_rows"):
		return
	if is_instance_valid(_traffic):
		_add_cars(simulation_node.nearest_agent_rows(_traffic.car_buffers, at, CARS_M, CARS_AT_MOST))
		for car in _cars:
			# The same car a frame ago is the nearest one of its look.
			var nearest := CAR_STEP_M
			for old in before:
				var step := old.centre.distance_to(car.centre)
				if old.kind == car.kind and step < nearest:
					nearest = step
					car.velocity = old.velocity
					if delta > 0.0:
						# Some frames draw the traffic where the last one did and the next makes up for
						# it: the mean of a few is its speed.
						var now := (car.centre - old.centre) / delta
						car.velocity = now if old.velocity == Vector2.ZERO else old.velocity.lerp(now, 0.25)
	if is_instance_valid(_parked):
		var from := Vector2i(((Vector2(at.x, at.z) - Vector2.ONE * CARS_M) / PARKED_CHUNK_M).floor())
		var to := Vector2i(((Vector2(at.x, at.z) + Vector2.ONE * CARS_M) / PARKED_CHUNK_M).floor())
		for x in range(from.x, to.x + 1):
			for z in range(from.y, to.y + 1):
				var rows: Dictionary = _parked.parked_rows.get(Vector2i(x, z), {})
				if not rows.is_empty():
					_add_cars(simulation_node.nearest_agent_rows(rows, at, CARS_M, CARS_AT_MOST), true)


# Cars from rows of a 3 x 4 transform, four custom floats and the bucket: a driving car's is its look
# times the tiers and its tier, a parked one's its look.
func _add_cars(rows: PackedFloat32Array, parked := false) -> void:
	var looks: Array = _traffic._vehicles.looks if is_instance_valid(_traffic) else []
	for i in range(0, rows.size() - 16, 17):
		var look := int(rows[i + 16]) / (1 if parked else VehicleResources.TIERS)
		if look >= looks.size():
			continue
		var size: Vector3 = looks[look]["size"]
		var car := _box(Vector2(rows[i + 3], rows[i + 11]),
			Vector2(rows[i + 2], rows[i + 10]).normalized() * size.x * 0.5,
			Vector2(rows[i], rows[i + 8]).normalized() * size.y * 0.5, rows[i + 7])
		car.is_car = true
		car.kind = -1 if parked else look
		car.place = Vector3(rows[i + 3], rows[i + 7], rows[i + 11])
		car.yaw = atan2(rows[i + 2], rows[i + 10])
		car.size = size
		_cars.append(car)


## How far the nearest building wall is from `at` along `way`, to about WALL_CELL_M; `reach` when
## there is none. For the echo of a drive.
func wall_distance(at: Vector2, way: Vector2, reach: float) -> float:
	var far := WALL_CELL_M * 0.75
	while far < reach:
		if _walls.has(Vector2i(((at + way * far) / WALL_CELL_M).floor())):
			return far
		far += WALL_CELL_M * 0.75
	return reach


## Whether the wall `wall_distance` found that `far` along `way` is a home's.
func is_home_wall(at: Vector2, way: Vector2, far: float) -> bool:
	return _home_walls.has(Vector2i(((at + way * far) / WALL_CELL_M).floor()))


## How much forest stands round `at`, 0 in the open to 1.
func trees_near(at: Vector2) -> float:
	var count := 0
	for x in range(-1, 2):
		for z in range(-1, 2):
			count += _trees.get(_key(at) + Vector2i(x, z), 0)
	return minf(count / FOREST_TREES, 1.0)


## Whether trees stand on the ground round `at`.
func in_stand(at: Vector2) -> bool:
	return _trees.get(_key(at), 0) >= STAND_TREES


## The signs and marker posts a circle at `at` touches that stand higher than `y`.
func signs_under(at: Vector2, radius: float, y: float) -> Array[Shape]:
	var found: Array[Shape] = []
	for shape: Shape in _cells.get(_key(at), []):
		if not shape.sign_at.is_empty() and y < shape.base_y + shape.sign_m and not _touch(shape, at, radius, y).is_empty():
			found.append(shape)
	return found


## Knocks sign `shape` over, away from `push`.
func knock_over(shape: Shape, push: Vector2) -> void:
	for cell: Array in _cells.values():
		cell.erase(shape)
	if is_instance_valid(_signs):
		_signs.knock_over(shape.sign_at[0], shape.sign_at[1], shape.sign_at[2], push)


func _key(at: Vector2) -> Vector2i:
	return Vector2i((at / CELL_M).floor())


func _read(key: Vector2i) -> void:
	var origin := Vector2(key) * CELL_M
	_read_fences(Vector2i((origin / FENCE_CHUNK_M).floor()))
	_cells[key] = []
	for shape: Shape in _fences.get(key, []):
		_cells[key].append(shape)
	if _buildings != null:
		_read_buildings(key, origin)
	if simulation_node.has_method("get_decorative_tree_patch"):
		_read_plants(key, origin)
	_read_poses(key, origin, _lamps, LAMP_RADIUS_M)
	_read_poses(key, origin, _signs, SIGN_RADIUS_M)


# Also into the squares beside it that a shape reaches, when they are read already or later.
func _add(shape: Shape, home: Vector2i) -> void:
	for x in range(-1, 2):
		for z in range(-1, 2):
			var key := home + Vector2i(x, z)
			var square := Rect2(Vector2(key) * CELL_M, Vector2.ONE * CELL_M)
			if key == home or square.grow(shape.reach + 2.0).has_point(shape.centre):
				if not _cells.has(key):
					_fences.get_or_add(key, []).append(shape)
				else:
					_cells[key].append(shape)


# The building parts of a 512 m chunk, once: each waits in the squares it covers.
func _find_parts(chunk: Vector2i) -> void:
	if _buildings == null or _part_chunks.has(chunk):
		return
	_part_chunks[chunk] = true
	var rows: PackedFloat32Array = simulation_node.get_building_part_rows(chunk)
	for i in range(0, rows.size() - 13, 14):
		var mesh := _part_mesh(int(rows[i + 12]))
		if mesh == null:
			continue
		var part := Part.new()
		part.mesh = mesh
		part.pose = Transform3D(
			Basis(Vector3(rows[i], rows[i + 4], rows[i + 8]), Vector3(rows[i + 1], rows[i + 5], rows[i + 9]),
				Vector3(rows[i + 2], rows[i + 6], rows[i + 10])),
			Vector3(rows[i + 3], rows[i + 7], rows[i + 11]))
		part.into = part.pose.affine_inverse()
		part.base_y = rows[i + 13]
		var box := part.pose * mesh.get_aabb()
		var from := _key(Vector2(box.position.x, box.position.z))
		var to := _key(Vector2(box.end.x, box.end.z))
		for x in range(from.x, to.x + 1):
			for z in range(from.y, to.y + 1):
				_parts.get_or_add(Vector2i(x, z), []).append(part)


## Where part `index` of every building `asset_id` stands round `at`.
func poses_of(asset_id: String, index: int, at: Vector2) -> Array[Transform3D]:
	var poses: Array[Transform3D] = []
	var mesh_id := _part_id(asset_id, index)
	if mesh_id < 0:
		return poses
	var mesh := _part_mesh(mesh_id)
	var seen: Dictionary[Part, bool] = {}
	var key := _key(at)
	for x in range(key.x - 1, key.x + 2):
		for z in range(key.y - 1, key.y + 2):
			for part: Part in _parts.get(Vector2i(x, z), []):
				if part.mesh == mesh and not seen.has(part):
					seen[part] = true
					poses.append(part.pose)
	return poses


## The near mesh of a building's part, which every such building draws, and its file.
func source_mesh(asset_id: String, index: int) -> Mesh:
	return _buildings.lod_renderer.get_source_mesh(asset_id, index)


func source_materials(mesh: Mesh) -> Array:
	return _buildings.lod_renderer.source_materials(mesh) if _buildings != null else []


func part_file(asset_id: String, index: int) -> String:
	var id := _part_id(asset_id, index)
	return "" if id < 0 else str(_buildings.lod_renderer.catalog[id].paths[0])


func _part_id(asset_id: String, index: int) -> int:
	if _buildings == null:
		return -1
	var catalog: Array = _buildings.lod_renderer.catalog
	return catalog.find_custom(func(part: Dictionary) -> bool: return part.asset_id == asset_id and part.part_index == index)


# The second tier has the walls of the first in fewer triangles.
func _part_mesh(id: int) -> ArrayMesh:
	var tiers: Array = _buildings.lod_renderer.meshes[id]
	return tiers[1] if tiers.size() > 1 and tiers[1] != null else tiers[0]


# With `most_us` it stops after that long, between two parts, and goes on when asked again.
func _read_buildings(key: Vector2i, origin: Vector2, most_us := 0) -> void:
	if _walled.has(key):
		return
	var began := Time.get_ticks_usec()
	for corner: Vector2 in [Vector2(-1.0, -1.0), Vector2(1.0, -1.0), Vector2(-1.0, 1.0), Vector2(1.0, 1.0)]:
		_find_parts(Vector2i(((origin + Vector2.ONE * CELL_M * 0.5 + corner * PART_REACH_M) / BUILDING_CHUNK_M).floor()))
	for part: Part in _parts.get(key, []):
		if part.placed:
			continue
		part.placed = true
		var lines := _outline(part.mesh, (part.base_y + BUMPER_M - part.pose.origin.y) / part.pose.basis.y.y)
		var home := _is_home(part.pose * part.mesh.get_aabb().get_center())
		for i in range(0, lines.size(), 2):
			_add_wall(part.pose * lines[i], part.pose * lines[i + 1], part.base_y, home)
		if most_us > 0 and Time.get_ticks_usec() - began > most_us:
			return
	_walled[key] = true


func _is_home(at: Vector3) -> bool:
	var centre: Variant = simulation_node.pick_building_at(at.x, at.z)
	if centre == null:
		return false
	if not _homes.has(centre):
		_homes[centre] = simulation_node.get_building_info_at(centre.x, centre.y).get("zone_type", "") == "residential"
	return _homes[centre]


# Where the mesh's triangles cross `height`: the walls at the car's bumper as pairs of points. So a
# canopy, a paved yard or a low step is open, and a post is as thick as it is.
func _outline(mesh: ArrayMesh, height: float) -> PackedVector3Array:
	var cache := [mesh, snappedf(height, 0.01)]
	if _outlines.has(cache):
		return _outlines[cache]
	# The first real encounter still determines the exact cut for this centimetre.
	var exact := [mesh, height]
	var lines: PackedVector3Array = _cuts[exact] if _cuts.has(exact) else _cut(mesh, height)
	_outlines[cache] = lines
	return lines


static func _cut(mesh: ArrayMesh, height: float) -> PackedVector3Array:
	var lines := PackedVector3Array()
	for surface in mesh.get_surface_count():
		if mesh.surface_get_primitive_type(surface) != Mesh.PRIMITIVE_TRIANGLES:
			continue
		var arrays := mesh.surface_get_arrays(surface)
		var points: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
		var indices := PackedInt32Array()
		if arrays[Mesh.ARRAY_INDEX] is PackedInt32Array:
			indices = arrays[Mesh.ARRAY_INDEX]
		else:
			indices = PackedInt32Array(range(points.size()))
		for i in range(0, indices.size() - 2, 3):
			var a := points[indices[i]]
			var b := points[indices[i + 1]]
			var c := points[indices[i + 2]]
			var up_a := a.y > height
			var up_b := b.y > height
			var up_c := c.y > height
			if up_a == up_b and up_b == up_c:
				continue
			if up_a != up_b:
				lines.append(a.lerp(b, (height - a.y) / (b.y - a.y)))
			if up_b != up_c:
				lines.append(b.lerp(c, (height - b.y) / (c.y - b.y)))
			if up_c != up_a:
				lines.append(c.lerp(a, (height - c.y) / (a.y - c.y)))
	return lines


# A stretch of wall, in every WALL_CELL_M square a car touching it can have a circle's middle in.
func _add_wall(from: Vector3, to: Vector3, base_y: float, home: bool) -> void:
	var a := Vector2(from.x, from.z)
	var b := Vector2(to.x, to.z)
	var low := Vector2i(((a.min(b) - Vector2.ONE * WALL_REACH_M) / WALL_CELL_M).floor())
	var high := Vector2i(((a.max(b) + Vector2.ONE * WALL_REACH_M) / WALL_CELL_M).floor())
	for x in range(low.x, high.x + 1):
		for z in range(low.y, high.y + 1):
			var middle := (Vector2(x, z) + Vector2(0.5, 0.5)) * WALL_CELL_M
			if middle.distance_to(Geometry2D.get_closest_point_to_segment(middle, a, b)) < WALL_REACH_M + WALL_CELL_M * 0.71:
				var walls: PackedVector3Array = _walls.get(Vector2i(x, z), PackedVector3Array())
				walls.append(Vector3(a.x, base_y, a.y))
				walls.append(Vector3(b.x, base_y, b.y))
				_walls[Vector2i(x, z)] = walls
				if home:
					_home_walls[Vector2i(x, z)] = true


func _read_plants(key: Vector2i, origin: Vector2) -> void:
	# With the undergrowth, which holds the rocks.
	var plants: PackedFloat32Array = simulation_node.get_decorative_tree_patch(origin, CELL_M, true)
	for i in range(0, plants.size() - 5, 6):
		var species := int(plants[i + 5]) & ((1 << Vegetation.SPECIES_BITS) - 1)
		if species == TreeSpecies.BUSH:
			continue
		var variant := ((int(plants[i + 5]) >> Vegetation.SPECIES_BITS) & PIN_MASK) - 1
		if species == TreeSpecies.ROCK and variant >= TreeSpecies.STUMP_FIRST_VARIANT:
			_read_dead_wood(Vector2(plants[i], plants[i + 2]), plants[i + 1], plants[i + 3], variant, key)
			continue
		var radius := (ROCK_RADIUS_M if species == TreeSpecies.ROCK else TRUNK_RADIUS_M) * plants[i + 4]
		if species == TreeSpecies.ROCK and radius < LOWEST_M:
			continue
		var plant := _circle(Vector2(plants[i], plants[i + 2]), radius, plants[i + 1])
		plant.made = "rock" if species == TreeSpecies.ROCK else "wood"
		if species != TreeSpecies.ROCK:
			plant.tall = _model_height(int(plants[i + 5])) * plants[i + 4]
		_add(plant, key)
		if species != TreeSpecies.ROCK:
			_trees[key] = _trees.get(key, 0) + 1
	var hedges: PackedFloat32Array = simulation_node.get_vegetation_hedge_runs(origin, CELL_M)
	for i in range(0, hedges.size() - 5, 6):
		var along := Vector2(cos(hedges[i + 3]), -sin(hedges[i + 3])) * hedges[i + 4] * 0.5
		var hedge := _box(Vector2(hedges[i], hedges[i + 2]), along,
			along.orthogonal().normalized() * HEDGE_HALF_WIDTH_M, hedges[i + 1])
		hedge.is_hedge = true
		_add(hedge, key)


# A stump stops a car as a small rock does; a fallen trunk along its whole length.
func _read_dead_wood(at: Vector2, base_y: float, yaw: float, variant: int, key: Vector2i) -> void:
	if variant < TreeSpecies.TRUNK_FIRST_VARIANT:
		var stump := _circle(at, STUMP_RADIUS_M, base_y)
		stump.made = "wood"
		_add(stump, key)
		return
	var trunk: Vector2 = TRUNK_HALVES_M[variant - TreeSpecies.TRUNK_FIRST_VARIANT]
	var along := Vector2(cos(yaw), -sin(yaw))
	var fallen := _box(at, along * trunk.x, along.orthogonal() * trunk.y, base_y)
	fallen.made = "wood"
	_add(fallen, key)


# The height of a tree's model, by the plant's packed species and variant.
func _model_height(code: int) -> float:
	if not _heights.has(code):
		var species := code & ((1 << Vegetation.SPECIES_BITS) - 1)
		var variant := maxi((code >> Vegetation.SPECIES_BITS & PIN_MASK) - 1, 0)
		_heights[code] = TREE_M
		if is_instance_valid(_vegetation) and variant < _vegetation.meshes[species].size():
			_heights[code] = (_vegetation.meshes[species][variant][0] as Mesh).get_aabb().end.y
	return _heights[code]


# Lamp posts or signs: five floats each, `x, y, z, yaw, kind` from their chunk's origin.
func _read_poses(key: Vector2i, origin: Vector2, renderer: Node, radius: float) -> void:
	if renderer == null:
		return
	var square := Rect2(origin, Vector2.ONE * CELL_M)
	for chunk: Vector2i in renderer.poses:
		var base: Vector3 = renderer.poses[chunk][0]
		var poses: PackedFloat32Array = renderer.poses[chunk][1]
		var counts := {}
		for i in range(0, poses.size() - 4, 5):
			var kind := int(poses[i + 4])
			if renderer == _signs and RoadSigns.MODELS[kind] == RoadSigns.CULVERT:
				continue
			var nth: int = counts.get(kind, 0)
			counts[kind] = nth + 1
			var at := Vector2(base.x + poses[i], base.z + poses[i + 2])
			if not square.has_point(at):
				continue
			var shape := _circle(at, radius, base.y + poses[i + 1])
			shape.made = "pole"
			if renderer == _signs:
				shape.sign_at = [chunk, kind, nth]
				shape.sign_m = RoadSigns.POST_SIZE_M.y if RoadSigns.MODELS[kind] == RoadSigns.MARKER_POST else SIGN_M
			_add(shape, key)


func _find_fences(renderer: Node) -> void:
	if renderer == null or not simulation_node.has_method("get_lot_fences"):
		return
	for piece: Dictionary in simulation_node.get_lot_fence_catalogue().get("pieces", []):
		# A piece without a model of its own is a building's (lot_fences.gd).
		var lods: PackedStringArray = piece["lods"]
		var mesh: Mesh = null if lods.is_empty() else renderer._resources.load_mesh(lods[0])
		if mesh != null and mesh.get_aabb().size.y > LOWEST_M:
			_fence_boxes[int(piece["code"])] = mesh.get_aabb()
	for chunk: Dictionary in simulation_node.get_lot_fences(-1, 0).get("chunks", []):
		_fence_rows[chunk["chunk"]] = chunk["rows"]


# Every fence bay, post, gate and yard prop of a chunk, once: a row is a 3 x 4 transform, the
# piece's code and its variant.
func _read_fences(chunk: Vector2i) -> void:
	if not _fence_rows.has(chunk):
		return
	var rows := _fence_rows[chunk]
	_fence_rows.erase(chunk)
	for i in range(0, rows.size() - 15, 16):
		if not _fence_boxes.has(int(rows[i + 12])):
			continue
		var box := _fence_boxes[int(rows[i + 12])]
		var x := Vector2(rows[i], rows[i + 8])
		var z := Vector2(rows[i + 2], rows[i + 10])
		var at := Vector2(rows[i + 3], rows[i + 11])
		var middle := box.get_center()
		var shape := _box(at + x * middle.x + z * middle.z, x * box.size.x * 0.5,
			z * maxf(box.size.z * 0.5, 0.05), rows[i + 7])
		shape.is_fence = int(rows[i + 12]) < YARD_PROP_CODE
		_add(shape, _key(at))


func _circle(centre: Vector2, radius: float, base_y: float) -> Shape:
	var shape := Shape.new()
	shape.centre = centre
	shape.reach = radius
	shape.base_y = base_y
	return shape


func _box(centre: Vector2, along: Vector2, across: Vector2, base_y: float) -> Shape:
	return _polygon(PackedVector2Array([centre - along - across, centre + along - across,
		centre + along + across, centre - along + across]), base_y)


func _polygon(points: PackedVector2Array, base_y: float) -> Shape:
	var shape := Shape.new()
	for point in points:
		shape.centre += point / points.size()
	for point in points:
		shape.reach = maxf(shape.reach, shape.centre.distance_to(point))
	shape.points = points
	shape.base_y = base_y
	return shape
