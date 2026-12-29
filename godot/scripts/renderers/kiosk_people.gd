# SPDX-License-Identifier: GPL-3.0-or-later

## Fittings and people of nearby kiosks. The building batches own the glazed shell and its paint.
extends Node3D

const Gym := preload("res://scripts/renderers/gym_people.gd")
const Figure := preload("res://scripts/tools/walker_figure.gd")
const BuildingMeshes := preload("res://scripts/renderers/building_meshes.gd")
const Windows := preload("res://scripts/renderers/window_materials.gd")
const Lighting := preload("res://scripts/core/scene_lighting.gd")
# The kiosk is in the Kuopio pack up to 0.3.6, and in one of its own beside a later one.
const ASSETS: PackedStringArray = ["kuopio:building.commercial.kiosk_1", "kioski:building.commercial.kiosk_1"]
const REACH := 70.0
const OUTSIDE := preload("res://assets/models/kiosk/kiosk_outside.glb")
const INSIDE := preload("res://assets/models/kiosk/kiosk_inside.glb")
const CLOSED := preload("res://assets/models/kiosk/kiosk_closed.glb")
# Keep the scenes cached for the figure constructor.
const MODELS := [preload("res://assets/models/people/man.glb"), preload("res://assets/models/people/woman.glb")]
const PAGES := [preload("res://assets/models/kiosk/tex/teletext_1.png"),
	preload("res://assets/models/kiosk/tex/teletext_2.png"),
	preload("res://assets/models/kiosk/tex/teletext_3.png"),
	preload("res://assets/models/kiosk/tex/teletext_4.png")]
static var _page_masks: Array[Texture2D] = []


class Visitor:
	extends Figure
	var clip: String
	var phase: float
	var held: MeshInstance3D

	func animate(seconds: float) -> void:
		act(clip, fposmod(seconds / 5.0 + phase, 1.0), true)
		if clip == "coffee":
			held.position = grip(true) + Vector3(0.036, 0.02, 0)
		elif clip == "paper":
			held.position = grip(true).lerp(grip(false), 0.5) + Vector3(0, 0.06, 0.055)


class Shop:
	var site := Node3D.new()
	var outside: Node3D
	var room: Node3D
	var open := false
	var hour := -1
	var people: Array[Visitor] = []
	var lights: Array[OmniLight3D] = []


var _sim: Node
var _shops: Dictionary[int, Shop] = {}
var _materials: Dictionary[Material, ShaderMaterial] = {}
var _room_light: ShaderMaterial
var _screen: ShaderMaterial
var _props: Array[Mesh] = []
var _wait := 0.0
var _elapsed := 0.0
var _page := -1


# Tiers switch by projected size. Every tier needs glass and must leave the bench and bin out.
static func shell_path(asset: String, path: String, tier: int) -> String:
	if asset in ASSETS and tier < 4 and path.get_file() == "lippakioski_corner_glazed_lod%d.glb" % tier:
		return "res://assets/models/kiosk/kiosk_lod%d.glb" % tier
	return path


func _init(simulation: Node) -> void:
	name = "KioskPeople"
	_sim = simulation
	if _page_masks.is_empty():
		for page: Texture2D in PAGES:
			_page_masks.append(BuildingMeshes.mipmapped(page.get_image(), BuildingMeshes.TextureRole.EMISSION))
	for scene: PackedScene in [INSIDE, CLOSED, OUTSIDE]:
		var model := scene.instantiate()
		for part: MeshInstance3D in model.find_children("*", "MeshInstance3D", true, false):
			for i in part.mesh.get_surface_count():
				var source: BaseMaterial3D = part.mesh.surface_get_material(i)
				if not _materials.has(source):
					_materials[source] = _material(source, scene == INSIDE)
		model.free()
	var cup := CylinderMesh.new()
	cup.top_radius = 0.045
	cup.bottom_radius = 0.032
	cup.height = 0.12
	cup.radial_segments = 12
	var red := StandardMaterial3D.new()
	red.albedo_color = Color("c74829")
	cup.material = Windows.create(red)
	var paper := QuadMesh.new()
	paper.size = Vector2(0.39, 0.31)
	var news := StandardMaterial3D.new()
	news.cull_mode = BaseMaterial3D.CULL_DISABLED
	news.albedo_texture = preload("res://assets/models/kiosk/tex/paper.png")
	paper.material = Windows.create(news)
	_props = [cup, paper]


func _material(source: BaseMaterial3D, inside: bool) -> ShaderMaterial:
	var lining := inside and source.resource_name == "kioski"
	var fixture := source.resource_name in ["tv_screen", "tubes"]
	var mask := source.albedo_texture if lining else source.emission_texture
	var paint := source
	if mask != null or fixture:
		var image := mask.get_image() if mask != null else Image.create_empty(1, 1, false, Image.FORMAT_RGBA8)
		if mask == null:
			image.fill(Color.WHITE)
		paint = source.duplicate() as BaseMaterial3D
		paint.emission_texture = BuildingMeshes.mipmapped(image, BuildingMeshes.TextureRole.EMISSION)
	if lining:
		_room_light = Windows.create(paint, true, 0.0)
		_room_light.set_shader_parameter("window_preview_clock", Vector2(12, -10))
		return _room_light
	if not fixture:
		return Windows.create(paint)
	# These are always on while the shop is open.
	var material := Windows.create(paint, true, 1.6)
	material.set_shader_parameter("window_preview_clock", Vector2(12, -10))
	if source.resource_name == "tv_screen":
		_screen = material
		material.set_shader_parameter("window_tint", Vector3.ONE)
	return material


func _model(scene: PackedScene, parent: Node3D) -> Node3D:
	var model := scene.instantiate() as Node3D
	for part: MeshInstance3D in model.find_children("*", "MeshInstance3D", true, false):
		for i in part.mesh.get_surface_count():
			part.set_surface_override_material(i, _materials[part.mesh.surface_get_material(i)])
	parent.add_child(model)
	return model


# The clock counts days from one. The first is Monday.
static func is_open(day: int, hour: int) -> bool:
	var weekday := posmod(day - 1, 7)
	return hour >= 7 + maxi(0, weekday - 4) and hour < 21


static func guests(key: int, hour: int) -> int:
	if hour in [8, 12, 17]:
		return 2
	if hour in [7, 9, 11, 13, 16, 18]:
		return 1
	return int(hash([key, hour]) % (5 if hour >= 19 else 2) == 0)


func _process(delta: float) -> void:
	_wait -= delta
	if _wait > 0 and _shops.is_empty():
		return
	var camera := get_viewport().get_camera_3d()
	if camera == null:
		return
	var eye := camera.global_position
	if _wait <= 0:
		_wait = 0.5
		_look(eye)
		if _shops.is_empty():
			return
	var playing := false
	var dark := 1.0 - smoothstep(-3.0, 8.0, Lighting.current_sun_elevation_deg)
	for key in _shops:
		var shop := _shops[key]
		shop.site.visible = eye.distance_squared_to(shop.site.position) < REACH * REACH
		if not shop.open:
			continue
		_light(shop, eye, dark)
		if not shop.site.visible:
			continue
		if not playing:
			playing = true
			_room_light.set_shader_parameter("window_strength", 0.32 * dark)
			_teletext(delta)
		for person in shop.people:
			person.animate(_elapsed)


func _look(eye: Vector3) -> void:
	var rows: Variant = _sim.get_buildings_near(eye, REACH + 3, ASSETS)
	if not rows is Array or (rows.is_empty() and _shops.is_empty()):
		return
	var wanted := {}
	var hour := int(Lighting.current_hour)
	var open := is_open(_sim.get_current_day(), hour)
	for row: Dictionary in rows:
		var pose := Gym._pose(row.pose)
		if eye.distance_squared_to(pose.origin) >= REACH * REACH:
			continue
		var key: int = row.key
		wanted[key] = true
		if not _shops.has(key):
			var new_shop := Shop.new()
			add_child(new_shop.site)
			new_shop.outside = _model(OUTSIDE, new_shop.site)
			_shops[key] = new_shop
		var shop := _shops[key]
		shop.site.transform = pose
		if shop.hour != hour or shop.open != open:
			_set_hour(shop, key, hour, open)
	for key: int in _shops.keys():
		if not wanted.has(key):
			_shops[key].site.free()
			_shops.erase(key)


func _set_hour(shop: Shop, key: int, hour: int, open: bool) -> void:
	if shop.room == null or shop.open != open:
		shop.lights.clear()
		shop.people.clear()
		if shop.room:
			shop.room.free()
		shop.room = _model(INSIDE if open else CLOSED, shop.site)
		for board in ["board_1", "board_2"]:
			shop.outside.get_node(board).visible = open
		if open:
			_person(shop, absi(hash(key)), "stand", shop.room.get_node("stand_keeper").position)
	shop.open = open
	shop.hour = hour
	if not open:
		return
	while shop.people.size() > 1:
		shop.people.pop_back().free()
	for i in guests(key, hour):
		var id := absi(hash([key, hour, i]))
		if i == 0:
			_person(shop, id, "coffee", shop.room.get_node("stand_guest").position)
		else:
			_person(shop, id, "paper", Vector3(1.43, 0, 2.24)).rotation.y = -0.75


func _person(shop: Shop, id: int, clip: String, at: Vector3) -> Figure:
	var person := Visitor.new(Gym.FIGURES[id % 2], {"top": Gym.TOPS[id / 2 % Gym.TOPS.size()],
		"hair": Gym.HAIR[id / 16 % Gym.HAIR.size()]})
	person.clip = clip
	person.position = at
	person.phase = float(id % 100) / 100.0
	shop.room.add_child(person)
	shop.people.append(person)
	if clip != "stand":
		var prop := MeshInstance3D.new()
		person.held = prop
		prop.mesh = _props[int(clip == "paper")]
		person.add_child(prop)
		if clip == "paper":
			prop.rotation.x = 0.57
	return person


func _teletext(delta: float) -> void:
	_elapsed += delta
	var page := int(_elapsed / 15.0) % PAGES.size()
	if page != _page:
		_page = page
		_screen.set_shader_parameter("texture_albedo", PAGES[page])
		_screen.set_shader_parameter("texture_emission", _page_masks[page])
	_screen.set_shader_parameter("window_strength", 1.3 + 0.045 * sin(_elapsed * 83.0))


func _light(shop: Shop, eye: Vector3, dark: float) -> void:
	var near := eye.distance_to(shop.site.position)
	if dark <= 0 or near >= 37.0:
		for lamp in shop.lights:
			lamp.free()
		shop.lights.clear()
		return
	if shop.lights.is_empty():
		for tv in [false, true]:
			var lamp := OmniLight3D.new()
			lamp.position = Vector3(0.72, 2.18, -1.32) if tv else Vector3(-0.2, 2.3, 0.45)
			lamp.light_color = Color("98caff") if tv else Color("ffe6bc")
			lamp.omni_range = 1.5 if tv else 5.3
			shop.room.add_child(lamp)
			shop.lights.append(lamp)
	var strength := dark * (1.0 - smoothstep(30.0, 37.0, near))
	shop.lights[0].light_energy = strength * 2.6
	shop.lights[1].light_energy = strength * 0.38
