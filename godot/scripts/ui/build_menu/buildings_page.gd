# SPDX-License-Identifier: GPL-3.0-or-later

## Buildings: every service building, farm and mine of the enabled packs, all together and by
## class. Only classes with buildings are listed; a pack's own class gets its id as its name and a
## plain icon. The tiles' pictures are the assets' thumbnails, read one a frame and kept.
## Rust methods called: get_service_building_assets(), get_industry_building_assets().
extends "res://scripts/ui/build_menu/build_page.gd"

## Class id and title in menu order; classes not named here follow in id order.
const CLASSES := [["healthcare", "Health"], ["police", "Police"], ["fire", "Fire and rescue"],
	["education", "Schools"], ["power", "Power"], ["water", "Water"], ["sewage", "Sewage"],
	["waste", "Waste"], ["government", "Public works"], ["parks", "Sport and parks"],
	["parking", "Parking"], ["transit", "Transport"], ["field", "Farms"], ["extractor", "Mines"],
	["forest", "Forestry"], ["none", "Industry"], ["cemetery", "Cemeteries"]]
# The classes that borrow another icon of the menu.
const CLASS_ICONS := {"forest": "trees", "none": "industrial", "cemetery": "parks"}

## A tile's picture was read.
signal picture_ready

# Pictures by file path, kept for the session; null for a file that cannot be read.
static var _photos: Dictionary = {}
var _waiting: Array[Dictionary] = []

func _ready() -> void:
	set_process(false)

func set_open(on: bool) -> void:
	# The enabled packs may have changed since the last visit.
	if on:
		forget()

func panel_height() -> float:
	var all := lists()
	return 252.0 if items_of(all[0]).size() > 6 else maxf(130.0, all.size() * 24.0 + 12.0)

func current() -> String:
	var tool: Node = null
	match input_manager.current_tool:
		InputManager.Tool.SERVICES: tool = input_manager.service_building_tool
		InputManager.Tool.INDUSTRY: tool = input_manager.industry_building_tool
	return "" if tool == null or tool.selected_asset_id.is_empty() else "a:" + tool.selected_asset_id

func pick(key: String) -> void:
	var asset: Dictionary = item(key).get("asset", {})
	if asset.is_empty():
		return
	if asset.has("area_kind"):
		input_manager.select_industry_asset(asset["asset_id"], str(asset.get("resource_id", "")))
	else:
		input_manager.select_service_asset(asset["asset_id"])

func _make_lists() -> Array:
	_waiting.clear()
	var by_class := {}
	for asset: Dictionary in input_manager.simulation_node.get_service_building_assets():
		_sort_in(by_class, str(asset.get("service_class", "")), asset)
	for asset: Dictionary in input_manager.simulation_node.get_industry_building_assets():
		_sort_in(by_class, str(asset.get("area_kind", "")), asset)
	var classes := CLASSES.map(func(named: Array) -> String: return named[0])
	var others := by_class.keys().filter(func(id: String) -> bool: return not id in classes)
	others.sort()
	var all := []
	var made := []
	for id: String in classes + others:
		if not by_class.has(id):
			continue
		var items: Array = by_class[id]
		items.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
			return [a["name"], a["key"]] < [b["name"], b["key"]])
		all.append_array(items)
		made.append({"id": id, "title": class_title(id), "icon": class_icon(id), "groups": [{"items": items}]})
	made.push_front({"id": "all", "title": "All", "icon": "buildings", "groups": [{"items": all}]})
	set_process(not _waiting.is_empty())
	return made

func _sort_in(by_class: Dictionary, id: String, asset: Dictionary) -> void:
	if not id.is_empty():
		by_class.get_or_add(id, []).append(_item(asset, id))

func _item(asset: Dictionary, id: String) -> Dictionary:
	var cost := float(asset.get("build_cost", 0.0))
	var made := {"key": "a:" + str(asset["asset_id"]), "name": str(asset.get("display_name", asset["asset_id"])),
		"shape": "building", "icon": asset_icon(asset, id), "asset": asset, "cost": cost, "price": "$" + _grouped(cost),
		"size": "%d × %d m" % [int(asset.get("lot_width_cells", 0)) * 10, int(asset.get("lot_depth_cells", 0)) * 10]}
	var path := str(asset.get("thumbnail", ""))
	if _photos.has(path):
		made["photo"] = _photos[path]
	elif not path.is_empty():
		made["waiting"] = true
		_waiting.append(made)
	return made

func _process(_delta: float) -> void:
	if _waiting.is_empty():
		set_process(false)
		return
	var made: Dictionary = _waiting.pop_front()
	var path: String = made["asset"]["thumbnail"]
	if not _photos.has(path):
		# A pack may name a picture it does not have.
		var image := Image.load_from_file(path) if FileAccess.file_exists(path) else null
		if image != null:
			image.generate_mipmaps()
		_photos[path] = null if image == null else ImageTexture.create_from_image(image)
	made["photo"] = _photos[path]
	made.erase("waiting")
	picture_ready.emit()

static func class_title(id: String) -> String:
	for named: Array in CLASSES:
		if named[0] == id:
			return named[1]
	return id.replace("_", " ").capitalize()

## The asset's own icon (its manifest `icon`) when the game has it, else its class's.
static func asset_icon(asset: Dictionary, id: String) -> String:
	var own := str(asset.get("icon", ""))
	return own if not own.is_empty() and Look.has_icon(own) else class_icon(id)

static func class_icon(id: String) -> String:
	if CLASS_ICONS.has(id):
		return CLASS_ICONS[id]
	return id if CLASSES.any(func(named: Array) -> bool: return named[0] == id) else "other"

static func _grouped(amount: float) -> String:
	var digits := str(roundi(amount))
	for at in range(digits.length() - 3, 0, -3):
		digits = digits.insert(at, ",")
	return digits
