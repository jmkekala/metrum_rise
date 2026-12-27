# SPDX-License-Identifier: GPL-3.0-or-later

## The crew of the construction sites near the camera, their lamps by night, and what is solid there
## (docs/economy.md "Private construction"). Only to be looked at: nobody of the simulation is meant.
## One pushes a barrow, one walks the scaffold's top deck, one stands at the gate and one by the digger;
## by night only the one at the gate is there. Nothing is done while no site is near but a look round
## twice a second.
##
## Rust methods called: get_sites_near()
extends Node3D

const WalkerFigure := preload("res://scripts/tools/walker_figure.gd")
const WindowMaterials := preload("res://scripts/renderers/window_materials.gd")
const StreetLights := preload("res://scripts/renderers/street_lights.gd")
const SceneLighting := preload("res://scripts/core/scene_lighting.gd")

const HAT := "res://assets/models/construction/hard_hat.glb"
const BARROW := "res://assets/models/construction/site_barrow.glb"
const LOOK_S := 0.5
## Sites are asked for this near; the people are gone further than the second.
const REACH_M := 130.0
const PEOPLE_M := 60.0
const FADE_M := 10.0
## The most sites with a crew.
const SITES := 4

const SQUARE_M := 4.0
const SOLID_M := 2.0

enum Job { BARROW, DECK, GATE, DIGGER }
const FIGURES: Array[String] = ["medic_man", "medic_man", "medic_woman", "medic_man"]
const JACKETS: Array[Color] = [Color(0.86, 0.84, 0.12), Color(0.93, 0.40, 0.08)]
const TROUSERS: Array[Color] = [Color(0.13, 0.15, 0.20), Color(0.80, 0.78, 0.14), Color(0.20, 0.20, 0.21)]
const HATS: Array[Color] = [Color(0.81, 0.81, 0.78), Color(0.89, 0.70, 0.16), Color(0.24, 0.36, 0.50)]
const BOOTS := Color(0.30, 0.22, 0.14)

const BARROW_MPS := 0.9
const DECK_MPS := 0.7
# How long a barrow is filled and emptied, and somebody turns round.
const STOP_S := 4.0
const TURN_S := 0.9
# From the pusher to the barrow's middle, and the room the two of them need before and behind.
const BARROW_AHEAD_M := 1.34
const BARROW_ROOM_M := Vector2(0.45, 2.2)
# The lamp's floodlights in its own frame.
const FLOODS_X: Array[float] = [-0.55, -0.18, 0.18, 0.55]
const FLOOD_AT := Vector3(0.0, 6.2, -0.07)
const FLOOD_WAY := Vector3(0.0, -0.62, 0.78)

var simulation_node: Node
# What a vehicle or a walker runs into, by the square it reaches: middle, half along, half across
# (x and z each), ground height.
var _solid: Dictionary[Vector2i, Array] = {}
var _boxes: Array[PackedFloat32Array] = []


class Worker:
	var figure: WalkerFigure
	var job := Job.GATE
	var barrow: Node3D
	var from := Vector3.ZERO
	var to := Vector3.ZERO
	var yaw := 0.0
	var phase := 0.0


class Site:
	var pose := Transform3D.IDENTITY
	var workers: Dictionary[int, Worker] = {}
	var lamps: Array[Node3D] = []


# By the building's key.
var _sites: Dictionary[int, Site] = {}
var _wait := 0.0
var _runs := true
var _clock := 0.0
static var _glow: Material
# Where the hat sits on the head bone, by figure.
static var _hat_seats: Dictionary[String, Transform3D] = {}


func _init(simulation: Node) -> void:
	name = "SitePeople"
	simulation_node = simulation


## What is solid round `at`, a circle of up to `SOLID_M` there: middle, half along, half across (x and z
## each) and the height of the ground, seven numbers a box. Read only.
func solid_at(at: Vector2) -> Array:
	return _solid.get(Vector2i((at / SQUARE_M).floor()), [])


## How many work now, for tests.
func count() -> int:
	var sum := 0
	for site: Site in _sites.values():
		sum += site.workers.size()
	return sum


func _process(delta: float) -> void:
	var camera := get_viewport().get_camera_3d()
	if camera == null:
		return
	_wait -= delta
	if _wait <= 0.0:
		_wait = LOOK_S
		_look(camera.global_position)
	if _runs:
		_clock += delta
	for site: Site in _sites.values():
		for worker: Worker in site.workers.values():
			_work(worker, delta if _runs else 0.0, camera.global_position)


func _look(eye: Vector3) -> void:
	var rows: Array = simulation_node.get_sites_near(eye, REACH_M)
	var night := SceneLighting.current_sun_elevation_deg < StreetLights.LAMPS_ON_ELEVATION_DEG
	var kept := {}
	var boxes: Array[PackedFloat32Array] = []
	for i in rows.size():
		var row: Dictionary = rows[i]
		var key: int = row["key"]
		kept[key] = true
		if not _sites.has(key):
			_sites[key] = Site.new()
		var site := _sites[key]
		site.pose = row["pose"]
		_runs = row["runs"]
		_crew(site, key, row, i < SITES and site.pose.origin.distance_to(eye) < PEOPLE_M + 40.0)
		_light(site, row["lamps"], night)
		var b := site.pose.basis
		var local: PackedFloat32Array = row["solid"]
		for k in range(0, local.size(), 4):
			var at := site.pose * Vector3(local[k], 0.0, local[k + 1])
			boxes.append(PackedFloat32Array([at.x, at.z, b.z.x * local[k + 3], b.z.z * local[k + 3],
				b.x.x * local[k + 2], b.x.z * local[k + 2], at.y]))
	for key: int in _sites.keys():
		if not kept.has(key):
			for worker: Worker in _sites[key].workers.values():
				_drop(worker)
			for lamp in _sites[key].lamps:
				lamp.queue_free()
			_sites.erase(key)
	if boxes == _boxes:
		return
	_boxes = boxes
	_solid.clear()
	for box in boxes:
		var reach := Vector2(absf(box[2]) + absf(box[4]), absf(box[3]) + absf(box[5])) + Vector2.ONE * SOLID_M
		var low := Vector2i(((Vector2(box[0], box[1]) - reach) / SQUARE_M).floor())
		var high := Vector2i(((Vector2(box[0], box[1]) + reach) / SQUARE_M).floor())
		for x in range(low.x, high.x + 1):
			for z in range(low.y, high.y + 1):
				_solid.get_or_add(Vector2i(x, z), []).append(box)


# Who is there now: each job that has its place.
func _crew(site: Site, key: int, row: Dictionary, near: bool) -> void:
	var places := {}
	if near:
		var walk: PackedVector3Array = row["walk"]
		var deck: PackedVector3Array = row["deck"]
		if walk.size() == 2:
			places[Job.BARROW] = [walk[0], walk[1], 0.0]
		if deck.size() == 2:
			places[Job.DECK] = [deck[0], deck[1], 0.0]
		for job: int in [Job.GATE, Job.DIGGER]:
			var stand: Variant = row["gate" if job == Job.GATE else "helper"]
			if stand != null:
				var at := Vector3(stand.x, stand.y, stand.z)
				places[job] = [at, at, stand.w]
	for job: int in site.workers.keys():
		if not places.has(job):
			_drop(site.workers[job])
			site.workers.erase(job)
	for job: int in places:
		if not site.workers.has(job):
			site.workers[job] = _hire(job, absi(hash([key, job])))
		var worker := site.workers[job]
		var place: Array = places[job]
		worker.from = site.pose * (place[0] as Vector3)
		worker.to = site.pose * (place[1] as Vector3)
		worker.yaw = site.pose.basis.get_euler().y + float(place[2])


func _hire(job: int, who: int) -> Worker:
	var worker := Worker.new()
	worker.job = job as Job
	worker.phase = float(who % 97) / 97.0
	worker.figure = WalkerFigure.new(FIGURES[(who + job) % FIGURES.size()], {
		"top": JACKETS[(who / 4 + job) % JACKETS.size()], "trousers": TROUSERS[who / 8 % TROUSERS.size()], "shoes": BOOTS})
	add_child(worker.figure)
	_put_hat(worker.figure, HATS[who / 32 % HATS.size()])
	if job == Job.BARROW:
		worker.barrow = (load(BARROW) as PackedScene).instantiate()
		_paint(worker.barrow)
		add_child(worker.barrow)
	return worker


func _drop(worker: Worker) -> void:
	worker.figure.queue_free()
	if worker.barrow != null:
		worker.barrow.queue_free()


# One frame of a worker, `delta` 0 while the game is paused.
func _work(worker: Worker, delta: float, eye: Vector3) -> void:
	var far := worker.from.distance_to(eye)
	var seen := far < PEOPLE_M
	worker.figure.visible = seen
	if worker.barrow != null:
		worker.barrow.visible = seen
	if not seen:
		return
	worker.figure.fade(smoothstep(PEOPLE_M - FADE_M, PEOPLE_M, far))
	var way := worker.to - worker.from
	var length := way.length()
	match worker.job:
		Job.GATE, Job.DIGGER:
			worker.figure.position = worker.from
			worker.figure.rotation.y = worker.yaw
			# Now and then the one by the digger waves it on.
			var beat := fposmod(_clock / 14.0 + 0.35, 1.0)
			var arm := smoothstep(0.0, 0.05, beat) * (1.0 - smoothstep(0.2, 0.26, beat)) if worker.job == Job.DIGGER else 0.0
			worker.figure.pose(delta, 0.0, 0.0, 0.0, arm)
		Job.BARROW:
			# Pushes it there and pulls it back the same way: there is no room to turn it round.
			var ahead := way / length
			length -= BARROW_ROOM_M.x + BARROW_ROOM_M.y
			var goes := length / BARROW_MPS
			var t := fposmod(_clock + worker.phase * 40.0, 2.0 * (goes + STOP_S))
			var back := t > goes + STOP_S
			var share := clampf((t - (goes + STOP_S if back else 0.0)) / goes, 0.0, 1.0)
			var walking := smoothstep(0.0, 0.4, share * goes) * (1.0 - smoothstep(goes - 0.4, goes, share * goes))
			if back:
				share = 1.0 - share
			var at := worker.from + ahead * (BARROW_ROOM_M.x + share * length)
			worker.figure.position = at
			worker.figure.rotation.y = atan2(ahead.x, ahead.z)
			worker.figure.pose(delta, fposmod(share * length / worker.figure.stride_m(1.0, 0.0), 1.0), walking, 0.0, 0.0, 0.0, 1)
			# The barrow's handles are behind it.
			worker.barrow.transform = Transform3D(Basis(Vector3.UP, worker.figure.rotation.y), at + ahead * BARROW_AHEAD_M)
		Job.DECK:
			var goes := length / DECK_MPS
			var t := fposmod(_clock + worker.phase * 40.0, 2.0 * (goes + TURN_S))
			var back := t > goes + TURN_S
			t -= goes + TURN_S if back else 0.0
			var share := minf(t / goes, 1.0)
			var turn := smoothstep(goes, goes + TURN_S, t) * PI
			worker.figure.position = worker.from.lerp(worker.to, 1.0 - share if back else share)
			worker.figure.rotation.y = atan2(way.x, way.z) + turn + (PI if back else 0.0)
			worker.figure.pose(delta, fposmod(share * length / worker.figure.stride_m(1.0, 0.0), 1.0),
				1.0 - smoothstep(goes - 0.3, goes, t) if t < goes else 0.35 * sin(minf((t - goes) / TURN_S, 1.0) * PI), 0.0)


# A site's lamps shine on the building once the street lamps do.
func _light(site: Site, poses: Array, night: bool) -> void:
	var wanted := poses.size() if night else 0
	while site.lamps.size() > wanted:
		(site.lamps.pop_back() as Node3D).queue_free()
	while site.lamps.size() < wanted:
		var lamp := Node3D.new()
		var light := SpotLight3D.new()
		light.position = FLOOD_AT + Vector3(0.0, 0.0, 0.1)
		light.basis = Basis.looking_at(FLOOD_WAY)
		light.light_color = Color(1.0, 0.93, 0.80)
		light.light_energy = 6.0
		light.light_specular = 0.3
		light.light_volumetric_fog_energy = 0.0
		light.spot_range = 34.0
		light.spot_angle = 58.0
		light.spot_attenuation = 1.0
		light.shadow_enabled = false
		light.distance_fade_enabled = true
		light.distance_fade_begin = REACH_M - 30.0
		light.distance_fade_length = 25.0
		lamp.add_child(light)
		for x in FLOODS_X:
			var pane := MeshInstance3D.new()
			var quad := QuadMesh.new()
			quad.size = Vector2(0.28, 0.34)
			quad.material = _glowing()
			pane.mesh = quad
			pane.position = FLOOD_AT + Vector3(x, 0.0, 0.0)
			pane.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
			lamp.add_child(pane)
		add_child(lamp)
		site.lamps.append(lamp)
	for i in site.lamps.size():
		site.lamps[i].transform = site.pose * (poses[i] as Transform3D)


static func _glowing() -> Material:
	if _glow == null:
		# Its own light, whatever falls on it.
		var white := StandardMaterial3D.new()
		white.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
		white.albedo_color = Color(3.0, 2.8, 2.4)
		_glow = white
	return _glow


static func _put_hat(figure: WalkerFigure, colour: Color) -> void:
	var skeleton: Skeleton3D = figure.find_children("*", "Skeleton3D", true, false)[0]
	var head := skeleton.find_bone("head")
	if not _hat_seats.has(figure.figure):
		_hat_seats[figure.figure] = skeleton.get_bone_global_rest(head).affine_inverse() * _crown(figure)
	var on := BoneAttachment3D.new()
	on.bone_name = "head"
	skeleton.add_child(on)
	var hat: Node3D = (load(HAT) as PackedScene).instantiate()
	_paint(hat, colour)
	hat.transform = _hat_seats[figure.figure]
	on.add_child(hat)


# The middle of the skull a little under its top, from the mesh as it rests.
static func _crown(figure: WalkerFigure) -> Transform3D:
	var mesh: Mesh = (figure.find_children("*", "MeshInstance3D", true, false)[0] as MeshInstance3D).mesh
	var points: PackedVector3Array = mesh.surface_get_arrays(0)[Mesh.ARRAY_VERTEX]
	var top := -INF
	for point in points:
		top = maxf(top, point.y)
	var low := Vector3.INF
	var high := -Vector3.INF
	for point in points:
		if point.y > top - 0.10:
			low = low.min(point)
			high = high.max(point)
	return Transform3D(Basis.IDENTITY, Vector3((low.x + high.x) * 0.5, top - 0.095, (low.z + high.z) * 0.5))


# Their colours are in the vertices; `over` paints all of it.
static func _paint(model: Node3D, over := Color.WHITE) -> void:
	for part: MeshInstance3D in model.find_children("*", "MeshInstance3D", true, false):
		var paint: BaseMaterial3D = part.mesh.surface_get_material(0).duplicate()
		paint.vertex_color_use_as_albedo = over == Color.WHITE
		if over != Color.WHITE:
			paint.albedo_color = over
		part.set_surface_override_material(0, WindowMaterials.create(paint))
